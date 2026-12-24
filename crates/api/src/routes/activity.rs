//! Swap activity history endpoints.

use axum::{
    extract::{Query, State},
    Json,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use std::sync::Arc;
use utoipa::ToSchema;

use crate::{
    error::{ApiError, Result},
    models::ApiResponse,
    state::AppState,
};

#[derive(Debug, Deserialize)]
pub struct SwapActivityQuery {
    pub limit: Option<i64>,
    pub before_ledger: Option<i64>,
    pub cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ActivityCursor {
    pub ledger: i64,
    pub event_id: String,
}

pub(crate) fn encode_cursor(ledger: i64, event_id: &str) -> String {
    URL_SAFE_NO_PAD.encode(format!("{ledger}|{event_id}"))
}

pub(crate) fn decode_cursor(cursor: &str) -> std::result::Result<ActivityCursor, ApiError> {
    let bytes = URL_SAFE_NO_PAD
        .decode(cursor)
        .map_err(|_| ApiError::BadRequest("invalid cursor".to_string()))?;
    let raw = String::from_utf8(bytes)
        .map_err(|_| ApiError::BadRequest("invalid cursor".to_string()))?;
    let (ledger_str, event_id) = raw
        .split_once('|')
        .ok_or_else(|| ApiError::BadRequest("invalid cursor".to_string()))?;
    if event_id.is_empty() {
        return Err(ApiError::BadRequest("invalid cursor".to_string()));
    }
    let ledger = ledger_str
        .parse::<i64>()
        .map_err(|_| ApiError::BadRequest("invalid cursor".to_string()))?;
    Ok(ActivityCursor {
        ledger,
        event_id: event_id.to_string(),
    })
}

/// Resolve effective pagination parameters for swap activity listing.
pub(crate) fn resolve_swap_activity_params(
    params: &SwapActivityQuery,
) -> std::result::Result<(i64, ActivityCursor), ApiError> {
    let limit = params.limit.unwrap_or(50).clamp(1, 100);
    let before_ledger = params.before_ledger.unwrap_or(i64::MAX);
    let cursor = match params.cursor.as_deref() {
        Some(c) => decode_cursor(c)?,
        None => ActivityCursor {
            ledger: before_ledger,
            event_id: String::new(),
        },
    };
    Ok((limit, cursor))
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SwapActivityItem {
    pub event_id: String,
    pub contract_id: String,
    pub ledger: i64,
    pub ledger_closed_at: Option<DateTime<Utc>>,
    pub paging_token: String,
    /// On-chain transaction hash when the source supplies one. Historical rows may not have it.
    pub tx_hash: Option<String>,
    pub sender: String,
    pub amount_in: String,
    pub amount_out: String,
    pub fee_amount: String,
    pub route: serde_json::Value,
    pub source_asset: Option<String>,
    pub destination_asset: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SwapActivityResponse {
    pub swaps: Vec<SwapActivityItem>,
    pub next_cursor: Option<String>,
}

#[utoipa::path(
    get,
    path = "/api/v1/activity/swaps",
    tag = "activity",
    params(
        ("limit" = Option<i64>, Query, description = "Maximum number of swaps to return, capped at 100."),
        ("before_ledger" = Option<i64>, Query, description = "Legacy cursor: return swaps before this ledger."),
        ("cursor" = Option<String>, Query, description = "Opaque continuation cursor returned by a previous response.")
    ),
    responses(
        (status = 200, description = "Recent indexed contract swaps", body = SwapActivityResponse),
        (status = 400, description = "Invalid cursor", body = ErrorResponse),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    )
)]
pub async fn list_swap_activity(
    State(state): State<Arc<AppState>>,
    Query(params): Query<SwapActivityQuery>,
    request_id: crate::middleware::RequestId,
) -> Result<Json<ApiResponse<SwapActivityResponse>>> {
    let (limit, cursor) = resolve_swap_activity_params(&params)?;
    let before_ledger = cursor.ledger;
    let before_event_id = cursor.event_id;

    let rows = sqlx::query(
        r#"
        SELECT
            event_id,
            contract_id,
            ledger,
            ledger_closed_at,
            paging_token,
            tx_hash,
            sender,
            amount_in::text AS amount_in,
            amount_out::text AS amount_out,
            fee_amount::text AS fee_amount,
            route,
            source_asset,
            destination_asset
        FROM contract_swap_activity
        WHERE ($2 = '' AND ledger < $1)
           OR ($2 <> '' AND (ledger < $1 OR (ledger = $1 AND event_id < $2)))
        ORDER BY ledger DESC, event_id DESC
        LIMIT $3
        "#,
    )
    .bind(before_ledger)
    .bind(&before_event_id)
    .bind(limit)
    .fetch_all(state.db.read_pool())
    .await?;

    let swaps: Vec<SwapActivityItem> = rows
        .into_iter()
        .map(|row| SwapActivityItem {
            event_id: row.get("event_id"),
            contract_id: row.get("contract_id"),
            ledger: row.get("ledger"),
            ledger_closed_at: row.get("ledger_closed_at"),
            paging_token: row.get("paging_token"),
            tx_hash: row.try_get("tx_hash").ok().flatten(),
            sender: row.get("sender"),
            amount_in: row.get("amount_in"),
            amount_out: row.get("amount_out"),
            fee_amount: row.get("fee_amount"),
            route: row.get("route"),
            source_asset: row.get("source_asset"),
            destination_asset: row.get("destination_asset"),
        })
        .collect();

    let next_cursor = if swaps.len() as i64 == limit {
        swaps
            .last()
            .map(|last| encode_cursor(last.ledger, &last.event_id))
    } else {
        None
    };

    Ok(Json(ApiResponse::new(
        SwapActivityResponse { swaps, next_cursor },
        request_id.to_string(),
    )))
}

#[cfg(test)]
mod tests {
    use super::{decode_cursor, encode_cursor, resolve_swap_activity_params, SwapActivityQuery};
    use base64::Engine as _;

    #[test]
    fn resolve_swap_activity_params_defaults_and_clamps_limit() {
        let (limit, cursor) = resolve_swap_activity_params(&SwapActivityQuery {
            limit: None,
            before_ledger: None,
            cursor: None,
        })
        .unwrap();
        assert_eq!(limit, 50);
        assert_eq!(cursor.ledger, i64::MAX);
        assert_eq!(cursor.event_id, "");

        let (limit, cursor) = resolve_swap_activity_params(&SwapActivityQuery {
            limit: Some(500),
            before_ledger: Some(90),
            cursor: None,
        })
        .unwrap();
        assert_eq!(limit, 100);
        assert_eq!(cursor.ledger, 90);
    }

    #[test]
    fn cursor_round_trip_and_invalid_cursor_rejected() {
        let encoded = encode_cursor(42, "evt-9");
        let decoded = decode_cursor(&encoded).unwrap();
        assert_eq!(decoded.ledger, 42);
        assert_eq!(decoded.event_id, "evt-9");

        let err = decode_cursor("not-base64!").unwrap_err();
        assert!(err.to_string().contains("invalid cursor") || err.to_string().contains("Bad request"));

        let err2 = decode_cursor(&super::URL_SAFE_NO_PAD.encode("nope")).unwrap_err();
        assert!(err2.to_string().contains("invalid cursor") || err2.to_string().contains("Bad request"));

        // Invalid cursors surface as a validation error through the query resolver.
        let resolver_err = resolve_swap_activity_params(&SwapActivityQuery {
            limit: None,
            before_ledger: None,
            cursor: Some("not-base64!".to_string()),
        })
        .unwrap_err();
        assert_eq!(resolver_err.to_string(), "Bad request: invalid cursor");
    }

    #[test]
    fn pages_across_same_ledger_without_skipping_events() {
        // Fixture: one ledger spans multiple pages. Ordered DESC by (ledger, event_id).
        let fixture = vec![
            ("evt-5", 100i64),
            ("evt-4", 100i64),
            ("evt-3", 100i64),
            ("evt-2", 99i64),
            ("evt-1", 99i64),
        ];

        let mut seen: Vec<String> = Vec::new();
        let mut cursor: Option<String> = None;
        let limit = 2usize;

        for _ in 0..10 {
            let (before_ledger, before_event_id) = match cursor.as_deref() {
                Some(c) => {
                    let d = decode_cursor(c).unwrap();
                    (d.ledger, d.event_id)
                }
                None if seen.is_empty() => (i64::MAX, String::new()),
                None => break,
            };

            let page: Vec<_> = fixture
                .iter()
                .filter(|(event_id, ledger)| {
                    if before_event_id.is_empty() {
                        *ledger < before_ledger
                    } else {
                        *ledger < before_ledger
                            || (*ledger == before_ledger && *event_id < before_event_id.as_str())
                    }
                })
                .take(limit)
                .cloned()
                .collect();

            if page.is_empty() {
                break;
            }
            for (event_id, ledger) in &page {
                seen.push(event_id.to_string());
                cursor = Some(encode_cursor(*ledger, event_id));
            }
            if page.len() < limit {
                cursor = None;
                break;
            }
        }

        assert_eq!(seen, vec!["evt-5", "evt-4", "evt-3", "evt-2", "evt-1"]);
        // no duplicates
        let mut dedup = seen.clone();
        dedup.sort();
        dedup.dedup();
        assert_eq!(dedup.len(), seen.len());
    }
}
