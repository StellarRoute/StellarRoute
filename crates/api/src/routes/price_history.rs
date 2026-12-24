//! Historical price endpoint for charting selected pairs.

use axum::{
    extract::{Path, State},
    Json,
};
use sqlx::Row;
use std::{collections::HashMap, sync::Arc, time::Duration};
use tracing::{debug, warn};

use crate::{
    cache,
    error::{ApiError, Result},
    models::{request::AssetPath, AssetInfo, PriceHistoryPoint, PriceHistoryResponse},
    state::AppState,
};

/// Return a 24h historical price series for a selected trading pair.
#[utoipa::path(
    get,
    path = "/api/v1/price-history/{base}/{quote}",
    tag = "trading",
    params(
        ("base" = String, Path, description = "Base asset (e.g. 'native', 'USDC', or 'USDC:ISSUER')"),
        ("quote" = String, Path, description = "Quote asset (e.g. 'native', 'USDC', or 'USDC:ISSUER')"),
    ),
    responses(
        (status = 200, description = "24h price history", body = PriceHistoryResponse),
        (
            status = 400,
            description = "Invalid asset",
            body = crate::models::ErrorResponse,
        ),
        (
            status = 404,
            description = "Trading pair not found",
            body = crate::models::ErrorResponse,
        ),
        (
            status = 500,
            description = "Internal server error",
            body = crate::models::ErrorResponse,
        ),
    )
)]
pub async fn get_price_history(
    State(state): State<Arc<AppState>>,
    Path((base, quote)): Path<(String, String)>,
) -> Result<Json<PriceHistoryResponse>> {
    debug!("Fetching price history for {}/{}", base, quote);

    if let Some(cache) = &state.cache {
        if let Ok(mut cache) = cache.try_lock() {
            match cache
                .get::<PriceHistoryResponse>(&cache::keys::price_history(&base, &quote))
                .await
            {
                crate::cache::CacheResult::Hit(cached) => {
                    debug!("Returning cached price history for {}/{}", base, quote);
                    return Ok(Json(cached));
                }
                crate::cache::CacheResult::Miss | crate::cache::CacheResult::Unavailable => {}
            }
        }
    }

    let base_asset = AssetPath::parse(&base)
        .map_err(|e| ApiError::InvalidAsset(format!("Invalid base asset: {}", e)))?;
    let quote_asset = AssetPath::parse(&quote)
        .map_err(|e| ApiError::InvalidAsset(format!("Invalid quote asset: {}", e)))?;

    let base_id = find_asset_id(&state, &base_asset).await?;
    let quote_id = find_asset_id(&state, &quote_asset).await?;
    let trading_pair_id = find_trading_pair_id(&state, base_id, quote_id).await?;

    let now = chrono::Utc::now();
    let sdex_points = query_sdex_points(state.db.read_pool(), trading_pair_id, now).await?;
    let amm_points = query_amm_points(state.db.read_pool(), base_id, quote_id, now).await?;

    let has_sdex = !sdex_points.is_empty();
    let has_amm = !amm_points.is_empty();
    let points = merge_price_history_points(sdex_points, amm_points);

    let response = PriceHistoryResponse {
        base_asset: asset_path_to_info(&base_asset),
        quote_asset: asset_path_to_info(&quote_asset),
        window: "24h".to_string(),
        source: price_history_source(has_sdex, has_amm),
        generated_at: now.timestamp_millis(),
        points,
    };

    if let Some(cache) = &state.cache {
        if let Ok(mut cache) = cache.try_lock() {
            let _ = cache
                .set(
                    &cache::keys::price_history(&base, &quote),
                    &response,
                    Duration::from_secs(30),
                )
                .await;
        }
    }

    Ok(Json(response))
}

async fn query_sdex_points(
    pool: &sqlx::PgPool,
    trading_pair_id: uuid::Uuid,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<Vec<PriceHistoryPoint>> {
    let rows = sqlx::query(
        r#"
        select
            (extract(epoch from date_trunc('hour', snapshot_time)) * 1000)::bigint as timestamp_ms,
            avg(mid_price)::text as price
        from orderbook_snapshots
        where trading_pair_id = $1
          and snapshot_time >= date_trunc('hour', $2::timestamptz) - interval '23 hours'
          and snapshot_time <= $2::timestamptz
          and mid_price is not null
        group by date_trunc('hour', snapshot_time)
        order by date_trunc('hour', snapshot_time) asc
        limit 24
        "#,
    )
    .bind(trading_pair_id)
    .bind(now)
    .fetch_all(pool)
    .await
    .map_err(|e| ApiError::Database(Arc::new(e)))?;

    Ok(rows_to_price_history_points(rows))
}

async fn query_amm_points(
    pool: &sqlx::PgPool,
    base_id: uuid::Uuid,
    quote_id: uuid::Uuid,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<Vec<PriceHistoryPoint>> {
    let rows = sqlx::query(
        r#"
        select
            (extract(epoch from date_trunc('hour', h.recorded_at)) * 1000)::bigint as timestamp_ms,
            avg((h.reserve_buying / nullif(h.reserve_selling, 0)))::text as price
        from amm_pool_reserve_history h
        inner join amm_pool_reserves r
          on r.pool_address = h.pool_address
        where r.selling_asset_id = $1
          and r.buying_asset_id = $2
          and h.recorded_at >= date_trunc('hour', $3::timestamptz) - interval '23 hours'
          and h.recorded_at <= $3::timestamptz
        group by date_trunc('hour', h.recorded_at)
        order by date_trunc('hour', h.recorded_at) asc
        limit 24
        "#,
    )
    .bind(base_id)
    .bind(quote_id)
    .bind(now)
    .fetch_all(pool)
    .await
    .map_err(|e| ApiError::Database(Arc::new(e)))?;

    Ok(rows_to_price_history_points(rows))
}

fn rows_to_price_history_points(rows: Vec<sqlx::postgres::PgRow>) -> Vec<PriceHistoryPoint> {
    rows.into_iter()
        .filter_map(|row| {
            let timestamp = row.get::<i64, _>("timestamp_ms");
            let price = row.get::<Option<String>, _>("price");
            price.map(|price| PriceHistoryPoint { timestamp, price })
        })
        .collect()
}

async fn find_asset_id(state: &AppState, asset: &AssetPath) -> Result<uuid::Uuid> {
    let asset_type = asset.to_asset_type();

    let row = if asset.asset_code == "native" {
        sqlx::query(
            r#"
            select a.id
            from assets a
            left join sdex_offers o
              on o.selling_asset_id = a.id or o.buying_asset_id = a.id
            where a.asset_type = $1
            group by a.id, a.created_at
            order by count(o.offer_id) desc, a.created_at asc
            limit 1
            "#,
        )
        .bind(&asset_type)
        .fetch_optional(state.db.read_pool())
        .await?
    } else {
        sqlx::query(
            r#"
            select id from assets
            where asset_type = $1
              and asset_code = $2
              and ($3::text is null or asset_issuer = $3)
            limit 1
            "#,
        )
        .bind(&asset_type)
        .bind(&asset.asset_code)
        .bind(&asset.asset_issuer)
        .fetch_optional(state.db.read_pool())
        .await?
    };

    match row {
        Some(row) => Ok(row.get("id")),
        None => {
            warn!("Asset not found: {:?}", asset);
            Err(ApiError::NotFound(format!(
                "Asset not found: {}",
                asset.asset_code
            )))
        }
    }
}

async fn find_trading_pair_id(
    state: &AppState,
    base_id: uuid::Uuid,
    quote_id: uuid::Uuid,
) -> Result<uuid::Uuid> {
    let row = sqlx::query(
        r#"
        select id
        from trading_pairs
        where base_asset_id = $1
          and counter_asset_id = $2
        limit 1
        "#,
    )
    .bind(base_id)
    .bind(quote_id)
    .fetch_optional(state.db.read_pool())
    .await?;

    match row {
        Some(row) => Ok(row.get("id")),
        None => {
            warn!(
                "Trading pair not found: base_id={:?}, quote_id={:?}",
                base_id, quote_id
            );
            Err(ApiError::NotFound("Trading pair not found".to_string()))
        }
    }
}

fn asset_path_to_info(asset: &AssetPath) -> AssetInfo {
    if asset.asset_code == "native" {
        AssetInfo::native()
    } else {
        AssetInfo::credit(asset.asset_code.clone(), asset.asset_issuer.clone())
    }
}

fn merge_price_history_points(
    sdex_points: Vec<PriceHistoryPoint>,
    amm_points: Vec<PriceHistoryPoint>,
) -> Vec<PriceHistoryPoint> {
    let mut points_by_timestamp: HashMap<i64, (Option<String>, Option<String>)> = HashMap::new();

    for point in sdex_points {
        points_by_timestamp
            .entry(point.timestamp)
            .and_modify(|(sdex_price, _)| {
                *sdex_price = Some(point.price.clone());
            })
            .or_insert((Some(point.price), None));
    }

    for point in amm_points {
        points_by_timestamp
            .entry(point.timestamp)
            .and_modify(|(_, amm_price)| {
                *amm_price = Some(point.price.clone());
            })
            .or_insert((None, Some(point.price)));
    }

    let mut points = points_by_timestamp
        .into_iter()
        .filter_map(|(timestamp, (sdex_price, amm_price))| {
            let price = match (sdex_price, amm_price) {
                (Some(_), Some(amm_price)) => Some(amm_price),
                (Some(sdex_price), None) => Some(sdex_price),
                (None, Some(amm_price)) => Some(amm_price),
                (None, None) => None,
            }?;

            Some(PriceHistoryPoint { timestamp, price })
        })
        .collect::<Vec<_>>();

    points.sort_by_key(|point| point.timestamp);
    points
}

fn price_history_source(has_sdex: bool, has_amm: bool) -> String {
    match (has_sdex, has_amm) {
        (true, true) => {
            "blended:orderbook_snapshots.mid_price+amm_pool_reserves.reserve_ratio".to_string()
        }
        (true, false) => "orderbook_snapshots.mid_price".to_string(),
        (false, true) => "amm_pool_reserves.reserve_ratio".to_string(),
        (false, false) => "none".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        merge_price_history_points, price_history_source, query_amm_points, query_sdex_points,
        PriceHistoryPoint,
    };
    use chrono::{DateTime, Duration, Timelike, Utc};
    use sqlx::postgres::PgPoolOptions;
    use uuid::Uuid;

    #[test]
    fn merges_sdex_and_amm_points_for_the_same_hour() {
        let sdex = vec![
            PriceHistoryPoint {
                timestamp: 1_700_000_000_000,
                price: "10.0".to_string(),
            },
            PriceHistoryPoint {
                timestamp: 1_700_000_360_000,
                price: "11.0".to_string(),
            },
        ];
        let amm = vec![PriceHistoryPoint {
            timestamp: 1_700_000_000_000,
            price: "12.0".to_string(),
        }];

        let points = merge_price_history_points(sdex, amm);

        assert_eq!(points.len(), 2);
        assert_eq!(points[0].price, "12.0");
        assert_eq!(points[1].price, "11.0");
    }

    #[test]
    fn returns_blended_source_when_both_sources_contribute() {
        let source = price_history_source(true, true);
        assert!(source.contains("blended"));
    }

    async fn test_pg_pool() -> sqlx::PgPool {
        let url = std::env::var("DATABASE_URL").unwrap_or_else(|_| {
            "postgresql://stellarroute:stellarroute_dev@localhost:5432/stellarroute".to_string()
        });
        PgPoolOptions::new()
            .max_connections(2)
            .connect(&url)
            .await
            .expect("Failed to connect to Postgres")
    }

    async fn seed_test_pair(pool: &sqlx::PgPool) -> (Uuid, Uuid, Uuid) {
        let base_id = Uuid::new_v4();
        let quote_id = Uuid::new_v4();
        let pair_id = Uuid::new_v4();
        let base_code = format!("B{}", &base_id.simple().to_string()[..6]);
        let quote_code = format!("Q{}", &quote_id.simple().to_string()[..6]);
        let issuer = format!("G{}", "A".repeat(55));

        sqlx::query(
            "INSERT INTO assets (id, asset_type, asset_code, asset_issuer) VALUES ($1, 'credit_alphanum12', $2, $3), ($4, 'credit_alphanum12', $5, $3)",
        )
        .bind(base_id)
        .bind(&base_code)
        .bind(&issuer)
        .bind(quote_id)
        .bind(&quote_code)
        .execute(pool)
        .await
        .expect("Failed to insert test assets");

        sqlx::query(
            "INSERT INTO trading_pairs (id, base_asset_id, counter_asset_id) VALUES ($1, $2, $3)",
        )
        .bind(pair_id)
        .bind(base_id)
        .bind(quote_id)
        .execute(pool)
        .await
        .expect("Failed to insert trading pair");

        (base_id, quote_id, pair_id)
    }

    async fn cleanup_test_pair(pool: &sqlx::PgPool, base_id: Uuid, quote_id: Uuid, pair_id: Uuid) {
        sqlx::query("DELETE FROM orderbook_snapshots WHERE trading_pair_id = $1")
            .bind(pair_id)
            .execute(pool)
            .await
            .ok();
        sqlx::query("DELETE FROM trading_pairs WHERE id = $1")
            .bind(pair_id)
            .execute(pool)
            .await
            .ok();
        sqlx::query(
            "DELETE FROM amm_pool_reserves WHERE selling_asset_id = $1 AND buying_asset_id = $2",
        )
        .bind(base_id)
        .bind(quote_id)
        .execute(pool)
        .await
        .ok();
        sqlx::query("DELETE FROM assets WHERE id IN ($1, $2)")
            .bind(base_id)
            .bind(quote_id)
            .execute(pool)
            .await
            .ok();
    }

    #[tokio::test]
    #[ignore = "requires live Postgres with migrations (run with --ignored)"]
    async fn keeps_newest_hour_and_bounds_to_24_buckets_across_25_touched_hours() {
        let pool = test_pg_pool().await;
        let (base_id, quote_id, pair_id) = seed_test_pair(&pool).await;
        let pool_address = format!("CPOOL{}", Uuid::new_v4().simple());

        // Non-hour-aligned reference instant: 14:30:00Z
        let now: DateTime<Utc> = "2026-12-19T14:30:00Z".parse().unwrap();
        let current_hour = now
            .with_minute(0)
            .unwrap()
            .with_second(0)
            .unwrap()
            .with_nanosecond(0)
            .unwrap();

        sqlx::query(
            r#"
            INSERT INTO amm_pool_reserves (
                pool_address, selling_asset_id, buying_asset_id,
                reserve_selling, reserve_buying, fee_bps, last_updated_ledger, updated_at
            )
            VALUES ($1, $2, $3, 1000, 2000, 30, 100, $4)
            "#,
        )
        .bind(&pool_address)
        .bind(base_id)
        .bind(quote_id)
        .bind(now)
        .execute(&pool)
        .await
        .expect("Failed to insert amm_pool_reserves");

        // Seed 25 touched clock-hour buckets:
        // - bucket 0 (24h ago, 14:45 yesterday, inside now - 24h)
        // - buckets 1..=23 (15:00 yesterday .. 13:00 today)
        // - bucket 24 (14:15 today, current partial hour)
        for offset in 0..=24_i64 {
            let ts = if offset == 0 {
                current_hour - Duration::hours(24) + Duration::minutes(45)
            } else if offset == 24 {
                current_hour + Duration::minutes(15)
            } else {
                current_hour - Duration::hours(24 - offset) + Duration::minutes(10)
            };

            let price_val = format!("{}.0", 10 + offset);
            sqlx::query(
                r#"
                INSERT INTO orderbook_snapshots (
                    trading_pair_id, snapshot_time, ledger_sequence, bids, asks, bid_count, ask_count, mid_price
                )
                VALUES ($1, $2, $3, '[]'::jsonb, '[]'::jsonb, 0, 0, $4::numeric)
                "#,
            )
            .bind(pair_id)
            .bind(ts)
            .bind(1000 + offset)
            .bind(&price_val)
            .execute(&pool)
            .await
            .expect("Failed to insert orderbook_snapshot");

            sqlx::query(
                r#"
                INSERT INTO amm_pool_reserve_history (
                    pool_address, reserve_selling, reserve_buying, recorded_at
                )
                VALUES ($1, 100, $2::numeric, $3)
                "#,
            )
            .bind(&pool_address)
            .bind(format!("{}", (10 + offset) * 100))
            .bind(ts)
            .execute(&pool)
            .await
            .expect("Failed to insert amm_pool_reserve_history");
        }

        let sdex_points = query_sdex_points(&pool, pair_id, now)
            .await
            .expect("query_sdex_points should succeed");
        let amm_points = query_amm_points(&pool, base_id, quote_id, now)
            .await
            .expect("query_amm_points should succeed");

        let current_hour_ms = current_hour.timestamp_millis();
        let dropped_oldest_ms = (current_hour - Duration::hours(24)).timestamp_millis();

        for (label, points) in [("sdex", &sdex_points), ("amm", &amm_points)] {
            assert_eq!(points.len(), 24, "{label} series must stay bounded to 24");
            assert!(
                points.windows(2).all(|w| w[0].timestamp < w[1].timestamp),
                "{label} points must be strictly chronological"
            );
            assert_eq!(
                points.last().unwrap().timestamp,
                current_hour_ms,
                "{label} must include the current partial hour"
            );
            assert!(
                points.iter().all(|p| p.timestamp != dropped_oldest_ms),
                "{label} must drop the oldest 25th bucket"
            );
        }

        sqlx::query("DELETE FROM amm_pool_reserve_history WHERE pool_address = $1")
            .bind(&pool_address)
            .execute(&pool)
            .await
            .ok();
        cleanup_test_pair(&pool, base_id, quote_id, pair_id).await;
    }

    #[tokio::test]
    #[ignore = "requires live Postgres with migrations (run with --ignored)"]
    async fn amm_chart_uses_reserve_snapshots_and_ages_out_stale_ones() {
        let pool = test_pg_pool().await;
        let (base_id, quote_id, pair_id) = seed_test_pair(&pool).await;
        let pool_address = format!("CPOOL{}", Uuid::new_v4().simple());

        let now: DateTime<Utc> = "2026-12-19T14:30:00Z".parse().unwrap();
        let current_hour = now
            .with_minute(0)
            .unwrap()
            .with_second(0)
            .unwrap()
            .with_nanosecond(0)
            .unwrap();

        let h_stale = current_hour - Duration::hours(25);
        let h_minus_3 = current_hour - Duration::hours(3);
        let h_minus_1 = current_hour - Duration::hours(1);

        // Initial current row
        sqlx::query(
            r#"
            INSERT INTO amm_pool_reserves (
                pool_address, selling_asset_id, buying_asset_id,
                reserve_selling, reserve_buying, fee_bps, last_updated_ledger, updated_at
            )
            VALUES ($1, $2, $3, 100, 200, 30, 100, $4)
            "#,
        )
        .bind(&pool_address)
        .bind(base_id)
        .bind(quote_id)
        .bind(h_minus_3)
        .execute(&pool)
        .await
        .expect("Failed to insert initial amm_pool_reserves");

        // Seed multiple snapshots including a stale one
        sqlx::query(
            r#"
            INSERT INTO amm_pool_reserve_history (
                pool_address, reserve_selling, reserve_buying, recorded_at
            )
            VALUES
                ($1, 100, 900, $2),
                ($1, 100, 200, $3),
                ($1, 100, 300, $4)
            "#,
        )
        .bind(&pool_address)
        .bind(h_stale + Duration::minutes(5))
        .bind(h_minus_3 + Duration::minutes(5))
        .bind(h_minus_1 + Duration::minutes(5))
        .execute(&pool)
        .await
        .expect("Failed to seed reserve snapshots");

        // Update the current row in amm_pool_reserves (simulating live pool update)
        sqlx::query(
            r#"
            UPDATE amm_pool_reserves
            SET reserve_selling = 100,
                reserve_buying = 500,
                last_updated_ledger = 200,
                updated_at = $2
            WHERE pool_address = $1
            "#,
        )
        .bind(&pool_address)
        .bind(now)
        .execute(&pool)
        .await
        .expect("Failed to update current amm_pool_reserves row");

        let amm_points = query_amm_points(&pool, base_id, quote_id, now)
            .await
            .expect("query_amm_points should succeed");

        let timestamps: Vec<i64> = amm_points.iter().map(|p| p.timestamp).collect();
        assert_eq!(
            timestamps,
            vec![h_minus_3.timestamp_millis(), h_minus_1.timestamp_millis()],
            "Earlier hours must remain visible after current row update and stale snapshots must age out"
        );

        sqlx::query("DELETE FROM amm_pool_reserve_history WHERE pool_address = $1")
            .bind(&pool_address)
            .execute(&pool)
            .await
            .ok();
        cleanup_test_pair(&pool, base_id, quote_id, pair_id).await;
    }
}
