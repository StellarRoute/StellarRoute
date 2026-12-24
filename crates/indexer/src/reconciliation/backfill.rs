//! Historical liquidity normalization backfill pipeline
//!
//! This module provides a production-safe mechanism to backfill and normalize
//! historical records from `sdex_offers` and `amm_pool_reserves` into the optimized
//! `normalized_liquidity` storage table.

use chrono::{DateTime, Utc};
use rust_decimal::prelude::ToPrimitive;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgPool, Row};
use std::sync::Arc;
use tokio::sync::{Mutex, RwLock};
use tracing::{error, info, warn};

use crate::error::Result;

const JOB_ID: &str = "historical_liquidity_normalization";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum BackfillStatus {
    Idle,
    Running,
    Paused,
    Completed,
    Error(String),
}

impl BackfillStatus {
    pub fn from_string(s: &str) -> Self {
        match s {
            "idle" => BackfillStatus::Idle,
            "running" => BackfillStatus::Running,
            "paused" => BackfillStatus::Paused,
            "completed" => BackfillStatus::Completed,
            _ => BackfillStatus::Error(s.to_string()),
        }
    }
}

impl std::fmt::Display for BackfillStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            BackfillStatus::Idle => "idle",
            BackfillStatus::Running => "running",
            BackfillStatus::Paused => "paused",
            BackfillStatus::Completed => "completed",
            BackfillStatus::Error(e) => e,
        };
        write!(f, "{}", s)
    }
}

#[derive(Debug, FromRow)]
pub struct BackfillCheckpoint {
    pub job_name: String,
    pub last_processed_id: i64,
    pub batch_size: i32,
    pub status: String,
    pub last_error: Option<String>,
    pub updated_at: DateTime<Utc>,
}

pub struct BackfillManager {
    pool: PgPool,
    status: Arc<RwLock<BackfillStatus>>,
    /// Serializes worker ownership across the pause/resume boundary. A worker
    /// holds this lock for its entire lifetime, so a resume cannot spawn a
    /// second worker until the in-flight batch observes the pause and exits.
    worker: Arc<Mutex<()>>,
}

impl BackfillManager {
    pub fn new(pool: PgPool) -> Self {
        Self {
            pool,
            status: Arc::new(RwLock::new(BackfillStatus::Idle)),
            worker: Arc::new(Mutex::new(())),
        }
    }

    /// Primary entry point to run the backfill pipeline
    pub async fn run_backfill(&self) -> Result<()> {
        let mut status = self.status.write().await;
        if matches!(*status, BackfillStatus::Running) {
            return Ok(());
        }
        // Mark Running only after the checkpoint insert succeeds so that a
        // failure here does not permanently lock out subsequent calls.
        drop(status);

        info!("Starting historical liquidity normalization backfill...");

        // Ensure checkpoint exists; do this before marking Running so that
        // a DB error here leaves the status Idle and the caller can retry.
        sqlx::query(
            "INSERT INTO backfill_checkpoints (job_name, last_processed_id, status) VALUES ($1, 0, 'running') ON CONFLICT (job_name) DO NOTHING"
        )
        .bind(JOB_ID)
        .execute(&self.pool)
        .await?;

        let mut status = self.status.write().await;
        if matches!(*status, BackfillStatus::Running) {
            // Another caller raced us; let them win.
            return Ok(());
        }
        *status = BackfillStatus::Running;
        drop(status);

        let manager = Self {
            pool: self.pool.clone(),
            status: self.status.clone(),
            worker: self.worker.clone(),
        };
        tokio::spawn(async move {
            // Acquire worker ownership before processing. If a previous worker
            // is still draining its in-flight batch after a pause, this waits
            // for it to exit instead of running concurrently.
            let _worker_guard = manager.worker.lock().await;

            // Re-check status after acquiring ownership: a pause may have been
            // requested while we were waiting for the previous worker.
            {
                let current_status = manager.status.read().await;
                if matches!(*current_status, BackfillStatus::Paused) {
                    return;
                }
            }

            if let Err(e) = manager.process_loop().await {
                error!("Backfill process failed: {:?}", e);
                let mut status = manager.status.write().await;
                *status = BackfillStatus::Error(e.to_string());

                let _ = sqlx::query("UPDATE backfill_checkpoints SET status = 'error', last_error = $2 WHERE job_name = $1")
                    .bind(JOB_ID)
                    .bind(e.to_string())
                    .execute(&manager.pool)
                    .await;
            }
        });

        Ok(())
    }

    /// Pause the currently running job
    pub async fn pause(&self) -> Result<()> {
        let mut status = self.status.write().await;
        *status = BackfillStatus::Paused;

        sqlx::query("UPDATE backfill_checkpoints SET status = 'paused' WHERE job_name = $1")
            .bind(JOB_ID)
            .execute(&self.pool)
            .await?;

        info!("Backfill job pause requested");
        Ok(())
    }

    /// Resume a previously paused job
    pub async fn resume(&self) -> Result<()> {
        self.run_backfill().await
    }

    /// Execute the backfill loop until completion, pause, or error.
    pub async fn process_loop(&self) -> Result<()> {
        loop {
            // Check if we should stop
            let current_status = self.status.read().await;
            if matches!(*current_status, BackfillStatus::Paused) {
                return Ok(());
            }
            drop(current_status);

            // 1. Fetch checkpoint
            let checkpoint: BackfillCheckpoint =
                sqlx::query_as("SELECT * FROM backfill_checkpoints WHERE job_name = $1")
                    .bind(JOB_ID)
                    .fetch_one(&self.pool)
                    .await?;

            // 2. Fetch batch of raw offers
            let rows = sqlx::query(
                "SELECT * FROM sdex_offers WHERE offer_id > $1 ORDER BY offer_id ASC LIMIT $2",
            )
            .bind(checkpoint.last_processed_id)
            .bind(checkpoint.batch_size)
            .fetch_all(&self.pool)
            .await?;

            if rows.is_empty() {
                // Also check AMM if needed, but for now let's focus on SDEX backfill
                // since AMM reserves are usually smaller in count and often indexed live
                info!("Historical backfill completed successfully");
                let mut status = self.status.write().await;
                *status = BackfillStatus::Completed;

                sqlx::query(
                    "UPDATE backfill_checkpoints SET status = 'completed' WHERE job_name = $1",
                )
                .bind(JOB_ID)
                .execute(&self.pool)
                .await?;
                return Ok(());
            }

            let mut last_id = checkpoint.last_processed_id;

            // 3. Normalize and Upsert
            for row in rows {
                let offer_id: i64 = row.get("offer_id");
                let price: Decimal = row.get("price");
                let amount: Decimal = row.get("amount");

                // Normalization (7 decimal places)
                let (price_e7, amount_e7) = match normalize_sdex_e7(price, amount) {
                    Ok(scaled) => scaled,
                    Err(reason) => {
                        warn!(
                            offer_id = offer_id,
                            price = %price,
                            amount = %amount,
                            reason = reason,
                            "Invalid historical SDEX record skipped during backfill"
                        );
                        last_id = offer_id;
                        continue;
                    }
                };

                sqlx::query(
                    r#"
                    INSERT INTO normalized_liquidity (
                        venue_type, venue_ref, selling_asset_id, buying_asset_id,
                        price, available_amount, price_e7, available_amount_e7,
                        source_ledger, updated_at
                    )
                    VALUES ('sdex', $1, $2, $3, $4, $5, $6, $7, $8, now())
                    ON CONFLICT (venue_type, venue_ref) DO UPDATE SET
                        price = EXCLUDED.price,
                        available_amount = EXCLUDED.available_amount,
                        price_e7 = EXCLUDED.price_e7,
                        available_amount_e7 = EXCLUDED.available_amount_e7,
                        source_ledger = EXCLUDED.source_ledger,
                        updated_at = now()
                    WHERE normalized_liquidity.source_ledger IS NULL
                       OR EXCLUDED.source_ledger >= normalized_liquidity.source_ledger
                    "#,
                )
                .bind(offer_id.to_string())
                .bind(row.get::<uuid::Uuid, _>("selling_asset_id"))
                .bind(row.get::<uuid::Uuid, _>("buying_asset_id"))
                .bind(price)
                .bind(amount)
                .bind(price_e7)
                .bind(amount_e7)
                .bind(row.get::<i64, _>("last_modified_ledger"))
                .execute(&self.pool)
                .await?;

                last_id = offer_id;
            }

            // 4. Update checkpoint
            sqlx::query("UPDATE backfill_checkpoints SET last_processed_id = $1, status = 'running', updated_at = now() WHERE job_name = $2")
                .bind(last_id)
                .bind(JOB_ID)
                .execute(&self.pool)
                .await?;

            info!("Processed historical batch up to offer_id: {}", last_id);

            // Yield to avoid blocking and stay "production-safe" (throttling)
            tokio::time::sleep(tokio::time::Duration::from_millis(50)).await;
        }
    }
}

/// Normalize SDEX `price` and `amount` to 7-decimal fixed-point integers (`e7`).
///
/// Returns an error diagnostic string when either value is non-positive or
/// overflows `i64` after scaling.
pub(crate) fn normalize_sdex_e7(
    price: Decimal,
    amount: Decimal,
) -> std::result::Result<(i64, i64), &'static str> {
    let scale_e7 = Decimal::from(10_000_000);
    let price_e7 = (price * scale_e7).to_i64().ok_or("price_e7 overflow")?;
    let amount_e7 = (amount * scale_e7).to_i64().ok_or("amount_e7 overflow")?;

    if price_e7 <= 0 {
        return Err("non-positive price_e7");
    }
    if amount_e7 <= 0 {
        return Err("non-positive amount_e7");
    }

    Ok((price_e7, amount_e7))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    #[test]
    fn test_normalization_precision_e7() {
        let scale_e7 = Decimal::from(10_000_000);

        let price = Decimal::from_str("1.2345678").unwrap();
        let price_e7 = (price * scale_e7).to_i64().unwrap();
        assert_eq!(price_e7, 12_345_678);

        let large_amount = Decimal::from_str("1000000.0000001").unwrap();
        let amount_e7 = (large_amount * scale_e7).to_i64().unwrap();
        assert_eq!(amount_e7, 10_000_000_000_001);
    }

    #[test]
    fn test_normalize_sdex_e7_rejects_invalid_and_accepts_valid() {
        assert_eq!(
            normalize_sdex_e7(Decimal::ZERO, Decimal::from(10)),
            Err("non-positive price_e7")
        );
        assert_eq!(
            normalize_sdex_e7(Decimal::from(10), Decimal::from(-1)),
            Err("non-positive amount_e7")
        );
        assert_eq!(
            normalize_sdex_e7(Decimal::from_str("1.5").unwrap(), Decimal::from(2)),
            Ok((15_000_000, 20_000_000))
        );
    }

    #[test]
    fn test_backfill_status_enum() {
        assert!(matches!(
            BackfillStatus::from_string("running"),
            BackfillStatus::Running
        ));
        assert!(matches!(
            BackfillStatus::from_string("paused"),
            BackfillStatus::Paused
        ));
        assert_eq!(BackfillStatus::Idle.to_string(), "idle");
    }

    async fn test_pg_pool() -> PgPool {
        let url = std::env::var("DATABASE_URL").unwrap_or_else(|_| {
            "postgresql://stellarroute:stellarroute_dev@localhost:5432/stellarroute".to_string()
        });
        sqlx::postgres::PgPoolOptions::new()
            .max_connections(2)
            .connect(&url)
            .await
            .expect("Failed to connect to Postgres")
    }

    async fn seed_test_assets(pool: &PgPool) -> (uuid::Uuid, uuid::Uuid) {
        let base_id = uuid::Uuid::new_v4();
        let quote_id = uuid::Uuid::new_v4();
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
        .expect("Failed to seed test assets");

        (base_id, quote_id)
    }

    static BACKFILL_TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    #[tokio::test]
    #[ignore = "requires live Postgres with migrations (run with --ignored)"]
    async fn test_backfill_advances_across_all_invalid_batch_to_valid_record() {
        let _guard = BACKFILL_TEST_LOCK.lock().await;
        let pool = test_pg_pool().await;
        let (base_id, quote_id) = seed_test_assets(&pool).await;

        let base_offer_id: i64 = 9_100_000;
        let invalid_1 = base_offer_id + 1;
        let invalid_2 = base_offer_id + 2;
        let valid_3 = base_offer_id + 3;

        for id in [invalid_1, invalid_2, valid_3] {
            sqlx::query(
                "DELETE FROM normalized_liquidity WHERE venue_type = 'sdex' AND venue_ref = $1",
            )
            .bind(id.to_string())
            .execute(&pool)
            .await
            .ok();
            sqlx::query("DELETE FROM sdex_offers WHERE offer_id = $1")
                .bind(id)
                .execute(&pool)
                .await
                .ok();
        }

        sqlx::query(
            r#"
            INSERT INTO sdex_offers (
                offer_id, seller, selling_asset_id, buying_asset_id,
                amount, price, last_modified_ledger
            )
            VALUES
                ($1, 'GSELLER1', $4, $5, 100.0, 0.0, 1000),
                ($2, 'GSELLER2', $4, $5, -5.0, 1.5, 1001),
                ($3, 'GSELLER3', $4, $5, 25.0, 2.5, 1002)
            "#,
        )
        .bind(invalid_1)
        .bind(invalid_2)
        .bind(valid_3)
        .bind(base_id)
        .bind(quote_id)
        .execute(&pool)
        .await
        .expect("Failed to seed sdex_offers");

        sqlx::query(
            r#"
            INSERT INTO backfill_checkpoints (job_name, last_processed_id, batch_size, status, last_error)
            VALUES ('historical_liquidity_normalization', $1, 2, 'running', NULL)
            ON CONFLICT (job_name) DO UPDATE SET
                last_processed_id = EXCLUDED.last_processed_id,
                batch_size = EXCLUDED.batch_size,
                status = EXCLUDED.status,
                last_error = NULL
            "#,
        )
        .bind(base_offer_id)
        .execute(&pool)
        .await
        .expect("Failed to set backfill checkpoint");

        let manager = BackfillManager::new(pool.clone());
        manager
            .process_loop()
            .await
            .expect("Backfill should advance past all-invalid batch and complete");

        let checkpoint = sqlx::query(
            "SELECT last_processed_id, status FROM backfill_checkpoints WHERE job_name = 'historical_liquidity_normalization'",
        )
        .fetch_one(&pool)
        .await
        .expect("Checkpoint row should exist");

        assert_eq!(checkpoint.get::<i64, _>("last_processed_id"), valid_3);
        assert_eq!(checkpoint.get::<String, _>("status"), "completed");

        let valid_count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*)::bigint FROM normalized_liquidity WHERE venue_type = 'sdex' AND venue_ref = $1",
        )
        .bind(valid_3.to_string())
        .fetch_one(&pool)
        .await
        .expect("Failed to count normalized_liquidity");
        assert_eq!(valid_count, 1);

        for id in [invalid_1, invalid_2, valid_3] {
            sqlx::query(
                "DELETE FROM normalized_liquidity WHERE venue_type = 'sdex' AND venue_ref = $1",
            )
            .bind(id.to_string())
            .execute(&pool)
            .await
            .ok();
            sqlx::query("DELETE FROM sdex_offers WHERE offer_id = $1")
                .bind(id)
                .execute(&pool)
                .await
                .ok();
        }
        sqlx::query("DELETE FROM assets WHERE id IN ($1, $2)")
            .bind(base_id)
            .bind(quote_id)
            .execute(&pool)
            .await
            .ok();
    }

    #[tokio::test]
    #[ignore = "requires live Postgres with migrations (run with --ignored)"]
    async fn test_backfill_failed_valid_row_write_remains_retryable() {
        let _guard = BACKFILL_TEST_LOCK.lock().await;
        let pool = test_pg_pool().await;
        let (base_id, quote_id) = seed_test_assets(&pool).await;

        let base_offer_id: i64 = 9_200_000;
        let invalid_1 = base_offer_id + 1;
        let valid_2 = base_offer_id + 2;
        let trigger_suffix = uuid::Uuid::new_v4().simple().to_string();
        let fn_name = format!("fail_valid_backfill_{}", trigger_suffix);
        let trg_name = format!("trg_fail_valid_backfill_{}", trigger_suffix);

        for id in [invalid_1, valid_2] {
            sqlx::query(
                "DELETE FROM normalized_liquidity WHERE venue_type = 'sdex' AND venue_ref = $1",
            )
            .bind(id.to_string())
            .execute(&pool)
            .await
            .ok();
            sqlx::query("DELETE FROM sdex_offers WHERE offer_id = $1")
                .bind(id)
                .execute(&pool)
                .await
                .ok();
        }

        sqlx::query(
            r#"
            INSERT INTO sdex_offers (
                offer_id, seller, selling_asset_id, buying_asset_id,
                amount, price, last_modified_ledger
            )
            VALUES
                ($1, 'GSELLER1', $3, $4, 100.0, 0.0, 1000),
                ($2, 'GSELLER2', $3, $4, 50.0, 1.5, 1001)
            "#,
        )
        .bind(invalid_1)
        .bind(valid_2)
        .bind(base_id)
        .bind(quote_id)
        .execute(&pool)
        .await
        .expect("Failed to seed sdex_offers");

        sqlx::query(
            r#"
            INSERT INTO backfill_checkpoints (job_name, last_processed_id, batch_size, status, last_error)
            VALUES ('historical_liquidity_normalization', $1, 2, 'running', NULL)
            ON CONFLICT (job_name) DO UPDATE SET
                last_processed_id = EXCLUDED.last_processed_id,
                batch_size = EXCLUDED.batch_size,
                status = EXCLUDED.status,
                last_error = NULL
            "#,
        )
        .bind(base_offer_id)
        .execute(&pool)
        .await
        .expect("Failed to set backfill checkpoint");

        let create_fn_sql = format!(
            "CREATE OR REPLACE FUNCTION {fn_name}() RETURNS trigger AS $$ \
             BEGIN \
               IF NEW.venue_ref = '{valid_2}' THEN \
                 RAISE EXCEPTION 'simulated write failure'; \
               END IF; \
               RETURN NEW; \
             END; $$ LANGUAGE plpgsql;"
        );
        sqlx::query(&create_fn_sql)
            .execute(&pool)
            .await
            .expect("Failed to create failure trigger function");

        let create_trg_sql = format!(
            "CREATE TRIGGER {trg_name} BEFORE INSERT OR UPDATE ON normalized_liquidity \
             FOR EACH ROW EXECUTE FUNCTION {fn_name}();"
        );
        sqlx::query(&create_trg_sql)
            .execute(&pool)
            .await
            .expect("Failed to create failure trigger");

        let manager = BackfillManager::new(pool.clone());
        let first_attempt = manager.process_loop().await;
        assert!(
            first_attempt.is_err(),
            "Valid row write failure should propagate error"
        );

        let checkpoint_after_fail: i64 = sqlx::query_scalar(
            "SELECT last_processed_id FROM backfill_checkpoints WHERE job_name = 'historical_liquidity_normalization'",
        )
        .fetch_one(&pool)
        .await
        .expect("Failed to read checkpoint");
        assert_eq!(
            checkpoint_after_fail, base_offer_id,
            "Checkpoint must not advance past failed valid row"
        );

        sqlx::query(&format!(
            "DROP TRIGGER IF EXISTS {trg_name} ON normalized_liquidity"
        ))
        .execute(&pool)
        .await
        .ok();
        sqlx::query(&format!("DROP FUNCTION IF EXISTS {fn_name}()"))
            .execute(&pool)
            .await
            .ok();

        manager
            .process_loop()
            .await
            .expect("Retry after transient write failure should succeed");

        let checkpoint_after_retry = sqlx::query(
            "SELECT last_processed_id, status FROM backfill_checkpoints WHERE job_name = 'historical_liquidity_normalization'",
        )
        .fetch_one(&pool)
        .await
        .expect("Checkpoint row should exist");
        assert_eq!(
            checkpoint_after_retry.get::<i64, _>("last_processed_id"),
            valid_2
        );
        assert_eq!(
            checkpoint_after_retry.get::<String, _>("status"),
            "completed"
        );

        let valid_count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*)::bigint FROM normalized_liquidity WHERE venue_type = 'sdex' AND venue_ref = $1",
        )
        .bind(valid_2.to_string())
        .fetch_one(&pool)
        .await
        .expect("Failed to count normalized_liquidity");
        assert_eq!(valid_count, 1);

        for id in [invalid_1, valid_2] {
            sqlx::query(
                "DELETE FROM normalized_liquidity WHERE venue_type = 'sdex' AND venue_ref = $1",
            )
            .bind(id.to_string())
            .execute(&pool)
            .await
            .ok();
            sqlx::query("DELETE FROM sdex_offers WHERE offer_id = $1")
                .bind(id)
                .execute(&pool)
                .await
                .ok();
        }
        sqlx::query("DELETE FROM assets WHERE id IN ($1, $2)")
            .bind(base_id)
            .bind(quote_id)
            .execute(&pool)
            .await
            .ok();
    }
}
