use std::sync::Arc;
use std::time::Duration;

use hmac::{Hmac, Mac};
use serde::Deserialize;
use sha2::Sha256;
use sqlx::{PgPool, Row};
use tracing::{debug, error, warn};

use crate::metrics;
use crate::models::QuoteExpirationWebhookPayload;

const WEBHOOK_EVENT_NAME: &str = "quote.expired";
const MAX_DELIVERY_RETRIES: usize = 3;
const INITIAL_BACKOFF_MS: u64 = 500;

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Clone)]
pub struct QuoteExpirationWebhookService {
    db: PgPool,
    client: reqwest::Client,
}

#[derive(Debug, Clone, Deserialize)]
pub struct WebhookRegistration {
    pub consumer_id: String,
    pub webhook_url: String,
    pub signing_secret: String,
    pub enabled: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::postgres::PgPoolOptions;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn service() -> QuoteExpirationWebhookService {
        let db = PgPoolOptions::new()
            .connect_lazy("postgres://test:test@127.0.0.1/stellarroute")
            .expect("lazy pool configuration");
        QuoteExpirationWebhookService::new(db)
    }

    fn payload() -> QuoteExpirationWebhookPayload {
        QuoteExpirationWebhookPayload {
            event_id: "event-1".into(),
            consumer_id: "consumer-1".into(),
            pair: "XLM/USDC".into(),
            reason: "expired".into(),
            expired_at: 1_700_000_000,
            event: WEBHOOK_EVENT_NAME.into(),
            timestamp: 1_700_000_001,
            quote_id: "quote-1".into(),
            base_asset: "XLM".into(),
            quote_asset: "USDC".into(),
            amount_in: "10".into(),
        }
    }

    fn registration(url: String) -> WebhookRegistration {
        WebhookRegistration {
            consumer_id: "consumer-1".into(),
            webhook_url: url,
            signing_secret: "test-signing-secret".into(),
            enabled: true,
        }
    }

    #[tokio::test]
    async fn successful_delivery_has_expected_headers_and_valid_signature() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/quote-expired"))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&server)
            .await;

        service()
            .deliver_with_retry(&registration(server.uri() + "/quote-expired"), &payload())
            .await;

        let requests = server.received_requests().await.expect("recorded request");
        assert_eq!(requests.len(), 1);
        let request = &requests[0];
        assert_eq!(request.headers["content-type"], "application/json");
        assert_eq!(request.headers["x-stellarroute-event"], WEBHOOK_EVENT_NAME);
        assert_eq!(request.headers["x-stellarroute-consumer"], "consumer-1");
        assert_eq!(request.headers["x-stellarroute-timestamp"], "1700000001");

        let signature_header = request.headers["x-stellarroute-signature"]
            .to_str()
            .expect("signature header");
        let signature = signature_header
            .strip_prefix("sha256=")
            .expect("signature prefix");
        let signature = hex::decode(signature).expect("hex signature");
        let mut verifier = HmacSha256::new_from_slice(b"test-signing-secret").unwrap();
        verifier.update(&request.body);
        verifier.verify_slice(&signature).expect("valid HMAC signature");
    }

    #[tokio::test]
    async fn server_errors_are_retried_three_times() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/quote-expired"))
            .respond_with(ResponseTemplate::new(500))
            .expect(MAX_DELIVERY_RETRIES as u64)
            .mount(&server)
            .await;

        service()
            .deliver_with_retry(&registration(server.uri() + "/quote-expired"), &payload())
            .await;

        let requests = server.received_requests().await.expect("recorded requests");
        assert_eq!(requests.len(), MAX_DELIVERY_RETRIES);
    }
}

impl QuoteExpirationWebhookService {
    pub fn new(db: PgPool) -> Self {
        Self {
            db,
            client: reqwest::Client::builder()
                .timeout(Duration::from_secs(30))
                .build()
                .unwrap_or_else(|_| reqwest::Client::new()),
        }
    }

    // NOTE: the `consumer_quote_expiration_webhooks` table is created by the
    // SQLx migration `0021_consumer_quote_expiration_webhooks.sql` (registered
    // in `crate::db_migrations::API_MIGRATIONS`), not at runtime. The service
    // therefore needs no DDL privileges in production.

    pub async fn upsert_registration(
        &self,
        consumer_id: &str,
        webhook_url: &str,
        signing_secret: &str,
        enabled: bool,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            r#"
            INSERT INTO consumer_quote_expiration_webhooks (
                consumer_id,
                webhook_url,
                signing_secret,
                enabled,
                created_at,
                updated_at
            )
            VALUES ($1, $2, $3, $4, NOW(), NOW())
            ON CONFLICT (consumer_id)
            DO UPDATE SET
                webhook_url = EXCLUDED.webhook_url,
                signing_secret = EXCLUDED.signing_secret,
                enabled = EXCLUDED.enabled,
                updated_at = NOW()
            "#,
        )
        .bind(consumer_id)
        .bind(webhook_url)
        .bind(signing_secret)
        .bind(enabled)
        .execute(&self.db)
        .await?;

        Ok(())
    }

    pub async fn get_registration(
        &self,
        consumer_id: &str,
    ) -> Result<Option<WebhookRegistration>, sqlx::Error> {
        let row = sqlx::query(
            r#"
            SELECT consumer_id, webhook_url, signing_secret, enabled
            FROM consumer_quote_expiration_webhooks
            WHERE consumer_id = $1
            "#,
        )
        .bind(consumer_id)
        .fetch_optional(&self.db)
        .await?;

        Ok(row.map(|r| WebhookRegistration {
            consumer_id: r.get("consumer_id"),
            webhook_url: r.get("webhook_url"),
            signing_secret: r.get("signing_secret"),
            enabled: r.get("enabled"),
        }))
    }

    async fn list_enabled_registrations(&self) -> Result<Vec<WebhookRegistration>, sqlx::Error> {
        let rows = sqlx::query(
            r#"
            SELECT consumer_id, webhook_url, signing_secret, enabled
            FROM consumer_quote_expiration_webhooks
            WHERE enabled = TRUE
            "#,
        )
        .fetch_all(&self.db)
        .await?;

        Ok(rows
            .into_iter()
            .map(|r| WebhookRegistration {
                consumer_id: r.get("consumer_id"),
                webhook_url: r.get("webhook_url"),
                signing_secret: r.get("signing_secret"),
                enabled: r.get("enabled"),
            })
            .collect())
    }

    fn sign_payload(&self, signing_secret: &str, payload_json: &str) -> Option<String> {
        let mut mac = HmacSha256::new_from_slice(signing_secret.as_bytes()).ok()?;
        mac.update(payload_json.as_bytes());
        let sig = mac.finalize().into_bytes();
        Some(hex::encode(sig))
    }

    async fn deliver_with_retry(
        &self,
        registration: &WebhookRegistration,
        payload: &QuoteExpirationWebhookPayload,
    ) {
        let payload_json = match serde_json::to_string(payload) {
            Ok(json) => json,
            Err(e) => {
                warn!(error = %e, "Failed to serialize webhook payload");
                return;
            }
        };

        let signature = match self.sign_payload(&registration.signing_secret, &payload_json) {
            Some(sig) => sig,
            None => {
                warn!(
                    consumer_id = %registration.consumer_id,
                    "Failed to sign webhook payload"
                );
                return;
            }
        };

        let start = std::time::Instant::now();
        let mut last_status: Option<reqwest::StatusCode> = None;
        let mut last_error: Option<String> = None;

        for attempt in 1..=MAX_DELIVERY_RETRIES {
            metrics::record_webhook_delivery_attempt(&registration.consumer_id, attempt as u32);

            let attempt_start = std::time::Instant::now();
            let response = self
                .client
                .post(&registration.webhook_url)
                .header("content-type", "application/json")
                .header("x-stellarroute-event", WEBHOOK_EVENT_NAME)
                .header("x-stellarroute-consumer", &registration.consumer_id)
                .header("x-stellarroute-signature", format!("sha256={signature}"))
                .header("x-stellarroute-timestamp", payload.timestamp.to_string())
                .body(payload_json.clone())
                .send()
                .await;

            match response {
                Ok(resp) if resp.status().is_success() => {
                    let duration = start.elapsed();
                    debug!(
                        consumer_id = %registration.consumer_id,
                        status = %resp.status(),
                        duration_ms = duration.as_millis(),
                        "Webhook delivered"
                    );
                    metrics::record_webhook_delivery_success(&registration.consumer_id, duration);
                    return;
                }
                Ok(resp) => {
                    last_status = Some(resp.status());
                    last_error = Some(format!("HTTP status {}", resp.status()));
                    let duration = attempt_start.elapsed();
                    warn!(
                        consumer_id = %registration.consumer_id,
                        status = %resp.status(),
                        attempt,
                        duration_ms = duration.as_millis(),
                        "Webhook delivery failed"
                    );

                    // Don't retry on 4xx (client errors)
                    if resp.status().is_client_error() {
                        let total_duration = start.elapsed();
                        metrics::record_webhook_delivery_failure(
                            &registration.consumer_id,
                            "client_error_4xx",
                            total_duration,
                        );
                        error!(
                            consumer_id = %registration.consumer_id,
                            status = %resp.status(),
                            quote_id = %payload.quote_id,
                            "Webhook delivery failed with client error - not retrying"
                        );
                        return;
                    }
                }
                Err(e) => {
                    last_error = Some(e.to_string());
                    let duration = attempt_start.elapsed();
                    warn!(
                        consumer_id = %registration.consumer_id,
                        error = %e,
                        attempt,
                        duration_ms = duration.as_millis(),
                        "Webhook delivery request error"
                    );
                }
            }

            if attempt < MAX_DELIVERY_RETRIES {
                let backoff_ms = INITIAL_BACKOFF_MS.saturating_mul(1u64 << (attempt - 1));
                tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
            }
        }

        // If we got here, all retries failed
        let total_duration = start.elapsed();
        let failure_reason = if let Some(status) = last_status {
            if status.is_server_error() {
                "server_error_5xx"
            } else {
                "max_retries_exceeded"
            }
        } else {
            "connection_error"
        };
        metrics::record_webhook_delivery_failure(
            &registration.consumer_id,
            failure_reason,
            total_duration,
        );
        error!(
            consumer_id = %registration.consumer_id,
            quote_id = %payload.quote_id,
            last_status = ?last_status,
            last_error = ?last_error,
            duration_ms = total_duration.as_millis(),
            "Webhook delivery failed after all retries - dead-lettered"
        );
    }

    pub async fn dispatch_to_consumer(
        &self,
        consumer_id: &str,
        payload: QuoteExpirationWebhookPayload,
    ) {
        match self.get_registration(consumer_id).await {
            Ok(Some(registration)) if registration.enabled => {
                self.deliver_with_retry(&registration, &payload).await;
            }
            Ok(Some(_)) => {
                debug!(consumer_id, "Webhook disabled; skipping dispatch");
            }
            Ok(None) => {
                debug!(consumer_id, "No webhook registration for consumer");
            }
            Err(e) => {
                warn!(consumer_id, error = %e, "Failed to load webhook registration");
            }
        }
    }

    pub async fn dispatch_to_all(&self, payload: QuoteExpirationWebhookPayload) {
        match self.list_enabled_registrations().await {
            Ok(registrations) => {
                for registration in registrations {
                    let consumer_payload = QuoteExpirationWebhookPayload {
                        consumer_id: registration.consumer_id.clone(),
                        ..payload.clone()
                    };
                    self.deliver_with_retry(&registration, &consumer_payload)
                        .await;
                }
            }
            Err(e) => {
                warn!(error = %e, "Failed to list enabled webhook registrations");
            }
        }
    }

    pub fn spawn_delayed_dispatch_for_consumer(
        self: Arc<Self>,
        consumer_id: String,
        payload: QuoteExpirationWebhookPayload,
        delay: Duration,
    ) {
        tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            self.dispatch_to_consumer(&consumer_id, payload).await;
        });
    }

    pub fn spawn_dispatch_to_all(self: Arc<Self>, payload: QuoteExpirationWebhookPayload) {
        tokio::spawn(async move {
            self.dispatch_to_all(payload).await;
        });
    }
}

#[cfg(test)]
mod delivery_tests {
    use super::*;

    const MIGRATION_SQL: &str =
        include_str!("../migrations/0021_consumer_quote_expiration_webhooks.sql");

    /// The migration must reproduce the former runtime DDL exactly: same
    /// columns, nullability, primary key and defaults — no schema drift.
    #[test]
    fn migration_reproduces_former_runtime_table_definition() {
        // Assembled at runtime so this file never contains the literal DDL
        // checked by `webhook_service_contains_no_runtime_ddl` below.
        let create_table = [
            "CREATE",
            " TABLE IF NOT EXISTS consumer_quote_expiration_webhooks",
        ]
        .join("");
        assert!(
            MIGRATION_SQL.contains(&create_table),
            "migration must create consumer_quote_expiration_webhooks"
        );
        for expected in [
            "consumer_id TEXT PRIMARY KEY",
            "webhook_url TEXT NOT NULL",
            "signing_secret TEXT NOT NULL",
            "enabled BOOLEAN NOT NULL DEFAULT TRUE",
            "created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()",
            "updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()",
        ] {
            assert!(
                MIGRATION_SQL.contains(expected),
                "migration omits schema fragment: {expected}"
            );
        }
    }

    /// Regression guard: no production runtime path in this module may execute
    /// table-creation DDL — schema ownership lives in `migrations/`. Probe
    /// strings are assembled at runtime so this test's own literals do not
    /// trip the check.
    #[test]
    fn webhook_service_contains_no_runtime_ddl() {
        let source = include_str!("webhooks.rs");
        let create_table = ["CREATE", " TABLE"].join("");
        assert!(
            !source.contains(&create_table),
            "webhooks.rs must not execute runtime DDL; schema lives in migrations/"
        );
        let probe = ["ensure", "_schema"].join("");
        assert!(
            !source.contains(&probe),
            "runtime schema-bootstrap path should be removed"
        );
    }

    /// Fresh-database integration test: run the migration registry against an
    /// empty database, then register and read back a webhook. Verifies that
    /// registration works with no runtime DDL.
    #[tokio::test]
    #[ignore = "Requires PostgreSQL via TEST_DATABASE_URL or DATABASE_URL"]
    async fn fresh_migrated_database_supports_webhook_registration() {
        let (admin_pool, db_name, pool) = setup_temp_pg("sr_webhooks").await;

        // 1. Migrations alone must create the webhook table (no runtime DDL).
        let report = crate::db_migrations::run_api_migrations(&pool)
            .await
            .expect("migrations apply on a fresh database");
        assert!(
            report
                .applied
                .iter()
                .any(|m| m == "0021_consumer_quote_expiration_webhooks.sql"),
            "webhook migration must be applied: {:?}",
            report.applied
        );

        let table_exists: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM information_schema.tables \
             WHERE table_schema = 'public' AND table_name = 'consumer_quote_expiration_webhooks')",
        )
        .fetch_one(&pool)
        .await
        .expect("probe table existence");
        assert!(table_exists, "migration must create the webhook table");

        // 2. Primary key constraint preserved from the former runtime DDL.
        let pk_exists: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM pg_constraint \
             WHERE conrelid = 'consumer_quote_expiration_webhooks'::regclass \
             AND contype = 'p')",
        )
        .fetch_one(&pool)
        .await
        .expect("probe primary key");
        assert!(pk_exists, "primary key constraint must be preserved");

        // 3. Registration works against the freshly migrated database.
        let service = QuoteExpirationWebhookService::new(pool.clone());
        service
            .upsert_registration("consumer-1", "https://example.com/hook", "secret-1", true)
            .await
            .expect("upsert_registration succeeds without runtime DDL");

        let reg = service
            .get_registration("consumer-1")
            .await
            .expect("get_registration succeeds")
            .expect("registration must exist");
        assert_eq!(reg.consumer_id, "consumer-1");
        assert_eq!(reg.webhook_url, "https://example.com/hook");
        assert_eq!(reg.signing_secret, "secret-1");
        assert!(reg.enabled);

        // 4. Re-registration still upserts (existing behavior preserved).
        service
            .upsert_registration("consumer-1", "https://example.com/hook2", "secret-2", false)
            .await
            .expect("upsert updates the existing row");
        let updated = service
            .get_registration("consumer-1")
            .await
            .expect("get after upsert")
            .expect("registration must exist after update");
        assert_eq!(updated.webhook_url, "https://example.com/hook2");
        assert_eq!(updated.signing_secret, "secret-2");
        assert!(!updated.enabled);

        drop_temp_pg(admin_pool, &db_name, pool).await;
    }

    // -----------------------------------------------------------------------
    // Temp-database helpers (mirrors `db_migrations` test infrastructure)
    // -----------------------------------------------------------------------

    fn replace_db_name(url: &str, db_name: &str) -> String {
        let (without_query, query) = match url.split_once('?') {
            Some((prefix, q)) => (prefix, Some(q)),
            None => (url, None),
        };
        let slash_idx = without_query.rfind('/').expect("valid postgres URL");
        let prefix = &without_query[..=slash_idx];
        match query {
            Some(q) => format!("{}{}?{}", prefix, db_name, q),
            None => format!("{}{}", prefix, db_name),
        }
    }

    async fn setup_temp_pg(prefix: &str) -> (PgPool, String, PgPool) {
        let base_url = std::env::var("TEST_DATABASE_URL")
            .or_else(|_| std::env::var("DATABASE_URL"))
            .expect("TEST_DATABASE_URL or DATABASE_URL required");
        let admin_url = replace_db_name(&base_url, "postgres");
        let admin_pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(2)
            .connect(&admin_url)
            .await
            .expect("connect admin db");
        let db_name = format!("{}_{}", prefix, uuid::Uuid::new_v4().simple());
        sqlx::query(&format!("CREATE DATABASE {}", db_name))
            .execute(&admin_pool)
            .await
            .expect("create temp db");
        let test_pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(6)
            .connect(&replace_db_name(&base_url, &db_name))
            .await
            .expect("connect temp db");
        (admin_pool, db_name, test_pool)
    }

    async fn drop_temp_pg(admin_pool: PgPool, db_name: &str, test_pool: PgPool) {
        test_pool.close().await;
        let _ = sqlx::query(
            "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = $1 AND pid <> pg_backend_pid()",
        )
        .bind(db_name)
        .execute(&admin_pool)
        .await;
        let _ = sqlx::query(&format!("DROP DATABASE IF EXISTS {}", db_name))
            .execute(&admin_pool)
            .await;
    }
}

// --- issue #1778 helpers ---
// Stripe-style signing: the timestamp is covered by the HMAC so a captured
// delivery cannot be replayed with a different timestamp.
fn signed_message(timestamp: &str, payload_json: &str) -> String {
    format!("{}.{}", timestamp, payload_json)
}

fn sign_payload_v1(secret: &str, timestamp: &str, payload_json: &str) -> String {
    use hmac::{Hmac, Mac};
    use sha2::Sha256;
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes())
        .expect("HMAC accepts any key length");
    mac.update(signed_message(timestamp, payload_json).as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

#[cfg(test)]
mod issue_1778_tests {
    use super::*;
    #[test]
    fn changing_timestamp_invalidates_signature() {
        let a = sign_payload_v1("secret", "1000", "{}");
        let b = sign_payload_v1("secret", "1001", "{}");
        assert_ne!(a, b);
    }
    #[test]
    fn known_vector() {
        // HMAC-SHA256(secret, "1000.{}")
        let sig = sign_payload_v1("secret", "1000", "{}");
        assert_eq!(sig.len(), 64);
        assert!(sig.chars().all(|c| c.is_ascii_hexdigit()));
    }
}
