//! Contract swap activity ingestion.

use crate::error::{IndexerError, Result};
use crate::soroban::SorobanEvent;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::PgPool;
use stellar_xdr::curr::{Limits, ReadXdr, ScVal};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwapActivity {
    pub event_id: String,
    pub contract_id: String,
    pub ledger: i64,
    pub ledger_closed_at: Option<DateTime<Utc>>,
    pub paging_token: String,
    pub tx_hash: Option<String>,
    pub sender: String,
    pub amount_in: i128,
    pub amount_out: i128,
    pub fee_amount: i128,
    pub route: Value,
    pub source_asset: Option<String>,
    pub destination_asset: Option<String>,
}

pub fn parse_swap_event(event: &SorobanEvent) -> Result<Option<SwapActivity>> {
    if event.event_type != "contract" || !event.in_successful_contract_call {
        return Ok(None);
    }

    let topics: Vec<String> = event
        .topics
        .iter()
        .map(|topic| normalize_topic(topic))
        .collect();

    if !topics.iter().any(|topic| topic == "swap") {
        return Ok(None);
    }

    let sender = topics
        .iter()
        .position(|topic| topic == "swap")
        .and_then(|idx| topics.get(idx + 1))
        .cloned()
        .or_else(|| topics.get(2).cloned())
        .ok_or_else(|| IndexerError::SorobanRpc("swap event missing sender topic".to_string()))?;

    let payload = parse_payload(event)?;
    let ledger_closed_at = DateTime::parse_from_rfc3339(&event.ledger_closed_at)
        .map(|dt| dt.with_timezone(&Utc))
        .ok();

    Ok(Some(SwapActivity {
        event_id: event.id.clone(),
        contract_id: event.contract_id.clone(),
        ledger: event.ledger as i64,
        ledger_closed_at,
        paging_token: event.paging_token.clone(),
        tx_hash: normalize_tx_hash(event.tx_hash.as_deref()),
        sender,
        amount_in: payload.amount_in,
        amount_out: payload.amount_out,
        fee_amount: payload.fee_amount,
        route: payload.route,
        source_asset: payload.source_asset,
        destination_asset: payload.destination_asset,
    }))
}

pub async fn ingest_swap_events(pool: &PgPool, events: &[SorobanEvent]) -> Result<u64> {
    let mut inserted = 0;

    for event in events {
        let activity = match parse_swap_event(event) {
            Ok(Some(activity)) => activity,
            Ok(None) => continue,
            Err(err) => {
                tracing::warn!(
                    event_id = %event.id,
                    contract_id = %event.contract_id,
                    ledger = event.ledger,
                    error = %err,
                    "skipping malformed swap activity event"
                );
                continue;
            }
        };

        let result = sqlx::query(
            r#"
            INSERT INTO contract_swap_activity (
                event_id,
                contract_id,
                ledger,
                ledger_closed_at,
                paging_token,
                tx_hash,
                sender,
                amount_in,
                amount_out,
                fee_amount,
                route,
                source_asset,
                destination_asset
            )
            VALUES (
                $1, $2, $3, $4, $5, $6,
                CAST($7 AS NUMERIC),
                CAST($8 AS NUMERIC),
                CAST($9 AS NUMERIC),
                CAST($10 AS JSONB),
                $11, $12, $13
            )
            ON CONFLICT (event_id) DO UPDATE
            SET tx_hash = COALESCE(contract_swap_activity.tx_hash, EXCLUDED.tx_hash)
            "#,
        )
        .bind(&activity.event_id)
        .bind(&activity.contract_id)
        .bind(activity.ledger)
        .bind(activity.ledger_closed_at)
        .bind(&activity.paging_token)
        .bind(&activity.tx_hash)
        .bind(&activity.sender)
        .bind(activity.amount_in.to_string())
        .bind(activity.amount_out.to_string())
        .bind(activity.fee_amount.to_string())
        .bind(activity.route.to_string())
        .bind(&activity.source_asset)
        .bind(&activity.destination_asset)
        .execute(pool)
        .await?;

        inserted += result.rows_affected();
    }

    Ok(inserted)
}

#[derive(Debug)]
struct ParsedPayload {
    amount_in: i128,
    amount_out: i128,
    fee_amount: i128,
    route: Value,
    source_asset: Option<String>,
    destination_asset: Option<String>,
}

fn normalize_tx_hash(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.to_string())
}

fn parse_payload(event: &SorobanEvent) -> Result<ParsedPayload> {
    if let Ok(value) = serde_json::from_str::<Value>(&event.value.xdr) {
        return parse_json_payload(value);
    }

    let scval = ScVal::from_xdr_base64(&event.value.xdr, Limits::none()).map_err(|err| {
        IndexerError::SorobanRpc(format!("failed to decode swap event value XDR: {err}"))
    })?;

    let ScVal::Vec(Some(values)) = scval else {
        return Err(IndexerError::SorobanRpc(
            "swap event value is not a tuple".to_string(),
        ));
    };

    let amount_in = values
        .first()
        .and_then(parse_scval_integer)
        .ok_or_else(|| IndexerError::SorobanRpc("swap event missing amount_in".to_string()))?;
    let amount_out = values
        .get(1)
        .and_then(parse_scval_integer)
        .ok_or_else(|| IndexerError::SorobanRpc("swap event missing amount_out".to_string()))?;
    let fee_amount = values
        .get(2)
        .and_then(parse_scval_integer)
        .ok_or_else(|| IndexerError::SorobanRpc("swap event missing fee_amount".to_string()))?;

    Ok(ParsedPayload {
        amount_in,
        amount_out,
        fee_amount,
        route: json!({ "xdr": event.value.xdr }),
        source_asset: None,
        destination_asset: None,
    })
}

fn parse_json_payload(value: Value) -> Result<ParsedPayload> {
    Ok(ParsedPayload {
        amount_in: json_i128(&value, "amount_in")?,
        amount_out: json_i128(&value, "amount_out")?,
        fee_amount: json_i128_any(&value, &["fee_amount", "fee"])?,
        route: value.get("route").cloned().unwrap_or_else(|| json!({})),
        source_asset: value
            .get("source_asset")
            .and_then(Value::as_str)
            .map(str::to_string),
        destination_asset: value
            .get("destination_asset")
            .and_then(Value::as_str)
            .map(str::to_string),
    })
}

fn json_i128(value: &Value, key: &str) -> Result<i128> {
    json_i128_any(value, &[key])
}

fn json_i128_any(value: &Value, keys: &[&str]) -> Result<i128> {
    for key in keys {
        if let Some(raw) = value.get(*key) {
            if let Some(parsed) = parse_json_i128(raw) {
                return Ok(parsed);
            }
        }
    }

    Err(IndexerError::SorobanRpc(format!(
        "swap event missing numeric field {}",
        keys.join("/")
    )))
}

fn parse_json_i128(raw: &Value) -> Option<i128> {
    match raw {
        Value::Number(number) => {
            if let Some(v) = number.as_i64() {
                return Some(i128::from(v));
            }
            if let Some(v) = number.as_u64() {
                return Some(i128::from(v));
            }
            // Larger values arrive as f64 without serde_json's arbitrary_precision
            // feature; reject them rather than lose precision.
            None
        }
        Value::String(s) => s.parse::<i128>().ok(),
        _ => None,
    }
}

fn normalize_topic(raw: &str) -> String {
    if let Ok(scval) = ScVal::from_xdr_base64(raw, Limits::none()) {
        match scval {
            ScVal::Symbol(symbol) => return symbol.to_string(),
            ScVal::String(value) => return value.to_string(),
            ScVal::Address(address) => return address.to_string(),
            _ => {}
        }
    }

    raw.trim_matches('"').to_string()
}

fn parse_scval_integer(val: &ScVal) -> Option<i128> {
    match val {
        ScVal::I128(parts) => Some(((parts.hi as i128) << 64) | (parts.lo as i128)),
        ScVal::U128(parts) => Some(((parts.hi as i128) << 64) | (parts.lo as i128)),
        ScVal::I64(v) => Some(*v as i128),
        ScVal::U64(v) => Some(*v as i128),
        ScVal::I32(v) => Some(*v as i128),
        ScVal::U32(v) => Some(*v as i128),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::soroban::SorobanEventValue;

    fn event(value: &str) -> SorobanEvent {
        SorobanEvent {
            event_type: "contract".to_string(),
            ledger: 42,
            ledger_closed_at: "2026-06-02T10:00:00Z".to_string(),
            contract_id: "CROUTER".to_string(),
            id: "evt-1".to_string(),
            paging_token: "42-1".to_string(),
            tx_hash: Some("txhash-abc-123".to_string()),
            topics: vec![
                "StellarRoute".to_string(),
                "swap".to_string(),
                "GTRADER".to_string(),
            ],
            value: SorobanEventValue {
                xdr: value.to_string(),
            },
            in_successful_contract_call: true,
        }
    }

    #[test]
    fn parses_mock_swap_event() {
        let parsed = parse_swap_event(&event(
            r#"{
                "amount_in": "1000",
                "amount_out": 987,
                "fee_amount": 3,
                "route": {"hops": 1},
                "source_asset": "XLM",
                "destination_asset": "USDC"
            }"#,
        ))
        .expect("parse")
        .expect("swap event");

        assert_eq!(parsed.event_id, "evt-1");
        assert_eq!(parsed.paging_token, "42-1");
        assert_eq!(parsed.tx_hash.as_deref(), Some("txhash-abc-123"));
        assert_eq!(parsed.sender, "GTRADER");
        assert_eq!(parsed.amount_in, 1000);
        assert_eq!(parsed.amount_out, 987);
        assert_eq!(parsed.fee_amount, 3);
        assert_eq!(parsed.source_asset.as_deref(), Some("XLM"));
        assert_eq!(parsed.destination_asset.as_deref(), Some("USDC"));
    }

    #[test]
    fn ignores_unsuccessful_events() {
        let mut event = event(r#"{"amount_in":1,"amount_out":1,"fee_amount":0}"#);
        event.in_successful_contract_call = false;

        assert!(parse_swap_event(&event).expect("parse").is_none());
    }

    #[test]
    fn preserves_missing_tx_hash_for_historical_records() {
        let mut e = event(r#"{"amount_in":"1","amount_out":"2","fee_amount":"0"}"#);
        e.tx_hash = None;
        let parsed = parse_swap_event(&e).expect("parse").expect("swap");
        assert_eq!(parsed.paging_token, "42-1");
        assert_eq!(parsed.tx_hash, None);
    }

    #[test]
    fn normalizes_blank_tx_hash_to_none() {
        let mut e = event(r#"{"amount_in":"1","amount_out":"2","fee_amount":"0"}"#);
        e.tx_hash = Some("   ".to_string());
        let parsed = parse_swap_event(&e).expect("parse").expect("swap");
        assert_eq!(parsed.tx_hash, None);
    }

    #[test]
    fn isolates_malformed_events_within_batch() {
        let valid_first = event(
            r#"{"amount_in":"100","amount_out":"90","fee_amount":"1"}"#,
        );
        let malformed = event(r#"{"amount_in":"not-a-number"}"#);
        let valid_last = event(
            r#"{"amount_in":"200","amount_out":"180","fee_amount":"2"}"#,
        );

        let batch = [valid_first, malformed, valid_last];

        let mut parsed = Vec::new();
        let mut diagnostics = Vec::new();
        for event in &batch {
            match parse_swap_event(event) {
                Ok(Some(activity)) => parsed.push(activity),
                Ok(None) => {}
                Err(err) => diagnostics.push((event.id.clone(), err.to_string())),
            }
        }

        assert_eq!(parsed.len(), 2);
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].0, "evt-1");
        assert!(diagnostics[0].1.contains("amount_in"));
    }

    #[test]
    fn parses_large_numeric_and_string_amounts_identically() {
        let large: i128 = i128::from(i64::MAX) + 1;
        let numeric = format!(
            r#"{{"amount_in":{large},"amount_out":{large},"fee_amount":{large}}}"#
        );
        let string = format!(
            r#"{{"amount_in":"{large}","amount_out":"{large}","fee_amount":"{large}"}}"#
        );

        let from_numeric = parse_swap_event(&event(&numeric)).unwrap().unwrap();
        let from_string = parse_swap_event(&event(&string)).unwrap().unwrap();

        assert_eq!(from_numeric.amount_in, large);
        assert_eq!(from_numeric.amount_out, large);
        assert_eq!(from_numeric.fee_amount, large);
        assert_eq!(from_numeric.amount_in, from_string.amount_in);
        assert_eq!(from_numeric.amount_out, from_string.amount_out);
        assert_eq!(from_numeric.fee_amount, from_string.fee_amount);
    }

    #[test]
    fn rejects_overflow_and_fractional_amounts() {
        let overflow = format!(
            r#"{{"amount_in":{},"amount_out":1,"fee_amount":1}}"#,
            i128::MAX as u128 + 1
        );
        assert!(parse_swap_event(&event(&overflow)).is_err());

        let fractional = r#"{"amount_in":1.5,"amount_out":1,"fee_amount":1}"#;
        assert!(parse_swap_event(&event(fractional)).is_err());
    }
}
