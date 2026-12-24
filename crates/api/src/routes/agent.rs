//! Agent feature endpoints (AI-37)
//!
//! All handlers here return 404 when the AI_AGENT_ENABLED flag is unset or
//! false. No existing route, schema, or error code is modified.

use axum::{http::StatusCode, response::IntoResponse, Json};
use serde::Serialize;
use utoipa::ToSchema;

use crate::{
    agent::{
        list_agent_tools, tools::supported_agent_tool_names, AgentToolsResponse,
    },
    models::ApiErrorCode,
};

/// Agent health response body
#[derive(Debug, Serialize, ToSchema)]
pub struct AgentHealthResponse {
    /// Whether the agent feature gate is currently open
    pub enabled: bool,
}

fn is_agent_enabled() -> bool {
    std::env::var("AI_AGENT_ENABLED")
        .ok()
        .map(|v| v == "1" || v.to_lowercase() == "true")
        .unwrap_or(false)
}

/// Agent health check
///
/// Returns 200 with `{"enabled": true}` when the agent feature flag is set.
/// Returns 404 when the flag is unset or false so the frontend chip shows
/// "off" without any extra configuration.
#[utoipa::path(
    get,
    path = "/api/v1/agent/health",
    tag = "agent",
    responses(
        (status = 200, description = "Agent feature gate is open", body = AgentHealthResponse),
        (status = 404, description = "Agent feature is disabled or not configured", body = ErrorResponse),
    )
)]
pub async fn agent_health() -> impl IntoResponse {
    if !is_agent_enabled() {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({
                "error": {
                    "code": ApiErrorCode::NotFound.as_str(),
                    "message": "Agent feature is disabled"
                }
            })),
        )
            .into_response();
    }

    (StatusCode::OK, Json(serde_json::json!({ "enabled": true }))).into_response()
}

/// List the static AI agent tool catalog.
///
/// Returns 200 with the seven non-executable tool descriptors when the flag is
/// enabled. Returns 404 when the flag is unset or false.
#[utoipa::path(
    get,
    path = "/api/v1/agent/tools",
    tag = "agent",
    responses(
        (status = 200, description = "Tool catalog returned", body = AgentToolsResponse),
        (status = 404, description = "Agent feature is disabled", body = ErrorResponse),
    )
)]
pub async fn agent_tools() -> impl IntoResponse {
    if !is_agent_enabled() {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({
                "error": {
                    "code": ApiErrorCode::NotFound.as_str(),
                    "message": "Agent feature is disabled"
                }
            })),
        )
            .into_response();
    }

    (
        StatusCode::OK,
        Json(AgentToolsResponse {
            tools: list_agent_tools(),
        }),
    )
        .into_response()
}

/// Validate an agent intent without storing it
///
/// Returns 404 when the agent feature flag is unset or false.
/// Returns 422 when the intent payload fails validation.
#[utoipa::path(
    post,
    path = "/api/v1/agent/intents/validate",
    tag = "agent",
    request_body(
        content = serde_json::Value,
        description = "Agent intent payload. Must include `type` and `amount`."
    ),
    responses(
        (status = 200, description = "Intent is valid; returns normalized fields"),
        (status = 404, description = "Agent feature is disabled", body = ErrorResponse),
        (status = 422, description = "Intent failed validation", body = ErrorResponse),
    )
)]
pub async fn agent_intents_validate(Json(body): Json<serde_json::Value>) -> impl IntoResponse {
    if !is_agent_enabled() {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({
                "error": {
                    "code": ApiErrorCode::NotFound.as_str(),
                    "message": "Agent feature is disabled"
                }
            })),
        )
            .into_response();
    }

    let intent_type = body
        .get("type")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let supported_types = supported_agent_tool_names();
    if !supported_types
        .iter()
        .any(|supported| supported == intent_type)
    {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(serde_json::json!({
                "error": {
                    "code": ApiErrorCode::ValidationError.as_str(),
                    "message": format!(
                        "type is missing or unsupported; allowed types: {}",
                        supported_types.join(", ")
                    )
                }
            })),
        )
            .into_response();
    }

    let amount = body
        .get("amount")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();

    if amount.is_empty() {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(serde_json::json!({
                "error": {
                    "code": ApiErrorCode::BadRequest.as_str(),
                    "message": "amount is required"
                }
            })),
        )
            .into_response();
    }

    if parse_valid_amount(&amount).is_none() {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(serde_json::json!({
                "error": {
                    "code": ApiErrorCode::ValidationError.as_str(),
                    "message": format!(
                        "amount must be a positive finite decimal with at most 7 fractional digits, got {}",
                        amount
                    )
                }
            })),
        )
            .into_response();
    }

    (
        StatusCode::OK,
        Json(serde_json::json!({
            "amount": amount,
            "type": intent_type
        })),
    )
        .into_response()
}

fn parse_valid_amount(amount: &str) -> Option<f64> {
    let mut parts = amount.split('.');
    let whole = parts.next().unwrap_or_default();
    let fraction = parts.next();

    let is_decimal = !whole.is_empty()
        && whole.bytes().all(|byte| byte.is_ascii_digit())
        && match (fraction, parts.next()) {
            (None, None) => true,
            (Some(fraction), None) => {
                !fraction.is_empty()
                    && fraction.len() <= 7
                    && fraction.bytes().all(|byte| byte.is_ascii_digit())
            }
            _ => false,
        };
    if !is_decimal {
        return None;
    }

    let value = amount.parse::<f64>().ok()?;
    (value.is_finite() && value > 0.0).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::parse_valid_amount;

    #[test]
    fn amount_validation_rejects_non_decimal_and_out_of_range_values() {
        for amount in ["inf", "NaN", "1e400", "1e2", "0.00000001", "-1"] {
            assert!(
                parse_valid_amount(amount).is_none(),
                "expected {amount} to be rejected"
            );
        }
    }

    #[test]
    fn amount_validation_accepts_positive_decimal_values() {
        for amount in ["10.5", "1.25", "1"] {
            assert!(
                parse_valid_amount(amount).is_some(),
                "expected {amount} to be accepted"
            );
        }
    }
}
