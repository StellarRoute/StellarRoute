//! Contract version metadata endpoint
//!
//! Exposes deployed contract version/hash via API for clients and SDKs.

use axum::{
    extract::{Path, State},
    Json,
};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use std::sync::Arc;
use utoipa::ToSchema;

use crate::{error::Result, state::AppState};

/// Contract version metadata
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ContractVersionMetadata {
    /// Contract name/identifier
    pub contract_name: String,
    /// Semantic version (e.g., "1.2.3")
    pub version: String,
    /// WASM hash (hex-encoded)
    pub wasm_hash: String,
    /// Network identifier (e.g., "mainnet", "testnet", "futurenet")
    pub network: String,
    /// Contract address on the network
    pub contract_address: Option<String>,
    /// Deployment timestamp (Unix timestamp in seconds)
    pub deployed_at: Option<i64>,
    /// Git commit SHA that built this version
    pub git_commit: Option<String>,
}

/// List all registered contract versions
#[utoipa::path(
    get,
    path = "/api/v1/contracts/registry",
    responses(
        (status = 200, description = "List of contract versions", body = Vec<ContractVersionMetadata>),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    ),
    tag = "Contracts"
)]
pub async fn list_contract_versions(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<ContractVersionMetadata>>> {
    // Query from database or config
    let rows = sqlx::query(
        r#"
        SELECT 
            contract_name,
            version,
            wasm_hash,
            network,
            contract_address,
            deployed_at,
            git_commit
        FROM contract_registry
        ORDER BY deployed_at DESC NULLS LAST, id DESC
        "#,
    )
    .fetch_all(state.db.read_pool())
    .await?;

    let contracts = rows.into_iter().map(contract_from_row).collect();
    Ok(Json(contracts))
}

/// Get specific contract version metadata
#[utoipa::path(
    get,
    path = "/api/v1/contracts/registry/{contract_name}",
    params(
        ("contract_name" = String, Path, description = "Contract name identifier")
    ),
    responses(
        (status = 200, description = "Contract version metadata", body = ContractVersionMetadata),
        (status = 404, description = "Contract not found", body = ErrorResponse),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    ),
    tag = "Contracts"
)]
pub async fn get_contract_version(
    State(state): State<Arc<AppState>>,
    Path(contract_name): Path<String>,
) -> Result<Json<ContractVersionMetadata>> {
    let row = sqlx::query(
        r#"
        SELECT 
            contract_name,
            version,
            wasm_hash,
            network,
            contract_address,
            deployed_at,
            git_commit
        FROM contract_registry
        WHERE contract_name = $1
        ORDER BY deployed_at DESC NULLS LAST, id DESC
        LIMIT 1
        "#,
    )
    .bind(&contract_name)
    .fetch_optional(state.db.read_pool())
    .await?
    .ok_or_else(|| {
        crate::error::ApiError::NotFound(format!("Contract '{}' not found", contract_name))
    })?;

    Ok(Json(contract_from_row(row)))
}

/// Get contract version by network
#[utoipa::path(
    get,
    path = "/api/v1/contracts/registry/{contract_name}/network/{network}",
    params(
        ("contract_name" = String, Path, description = "Contract name identifier"),
        ("network" = String, Path, description = "Network identifier (mainnet, testnet, futurenet)")
    ),
    responses(
        (status = 200, description = "Contract version metadata", body = ContractVersionMetadata),
        (status = 404, description = "Contract not found", body = ErrorResponse),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    ),
    tag = "Contracts"
)]
pub async fn get_contract_version_by_network(
    State(state): State<Arc<AppState>>,
    Path((contract_name, network)): Path<(String, String)>,
) -> Result<Json<ContractVersionMetadata>> {
    let row = sqlx::query(
        r#"
        SELECT 
            contract_name,
            version,
            wasm_hash,
            network,
            contract_address,
            deployed_at,
            git_commit
        FROM contract_registry
        WHERE contract_name = $1 AND network = $2
        ORDER BY deployed_at DESC NULLS LAST, id DESC
        LIMIT 1
        "#,
    )
    .bind(&contract_name)
    .bind(&network)
    .fetch_optional(state.db.read_pool())
    .await?
    .ok_or_else(|| {
        crate::error::ApiError::NotFound(format!(
            "Contract '{}' not found on network '{}'",
            contract_name, network
        ))
    })?;

    Ok(Json(contract_from_row(row)))
}

fn contract_from_row(row: sqlx::postgres::PgRow) -> ContractVersionMetadata {
    ContractVersionMetadata {
        contract_name: row.get("contract_name"),
        version: row.get("version"),
        wasm_hash: row.get("wasm_hash"),
        network: row.get("network"),
        contract_address: row.get("contract_address"),
        deployed_at: row.get("deployed_at"),
        git_commit: row.get("git_commit"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Regression test for #1891: undated records must sort behind dated ones,
    /// and ties must resolve deterministically via the shared `id DESC` tie-break.
    #[test]
    fn ordering_places_undated_records_last_with_stable_tie_break() {
        // Mirrors the SQL ordering: deployed_at DESC NULLS LAST, id DESC.
        let mut rows: Vec<(Option<i64>, i64)> = vec![(None, 3), (Some(100), 1), (Some(200), 2)];
        rows.sort_by(|a, b| match (a.0, b.0) {
            (Some(x), Some(y)) => y.cmp(&x).then_with(|| b.1.cmp(&a.1)),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => b.1.cmp(&a.1),
        });

        // Newest dated row first, undated row last.
        assert_eq!(rows[0], (Some(200), 2));
        assert_eq!(rows[1], (Some(100), 1));
        assert_eq!(rows[2], (None, 3));

        // Ties on deployed_at resolve deterministically by id DESC.
        let mut tied: Vec<(Option<i64>, i64)> = vec![(Some(100), 1), (Some(100), 2)];
        tied.sort_by(|a, b| match (a.0, b.0) {
            (Some(x), Some(y)) => y.cmp(&x).then_with(|| b.1.cmp(&a.1)),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => b.1.cmp(&a.1),
        });
        assert_eq!(tied[0], (Some(100), 2));
        assert_eq!(tied[1], (Some(100), 1));
    }
}
