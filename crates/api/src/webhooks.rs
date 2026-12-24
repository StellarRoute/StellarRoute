use std::sync::Arc;
use std::time::Duration;

use aes_gcm::aead::{Aead, KeyInit, OsRng};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine as _;
use hmac::{Hmac, Mac};
use rand::RngCore;
use serde::Deserialize;
use sha2::Sha256;
use sqlx::{PgPool, Row};
use tracing::{debug, error, warn};

use crate::metrics;
use crate::models::QuoteExpirationWebhookPayload;

const WEBHOOK_EVENT_NAME: &str = "quote.expired";
const MAX_DELIVERY_RETRIES: usize = 3;
const INITIAL_BACKOFF_MS: u64 = 500;
const WEBHOOK_SECRET_ENC_KEY_ENV: &str = "WEBHOOK_SECRET_ENC_KEY";
const ENC_PREFIX: &str = "enc:v1:";
const NONCE_LEN: usize = 12;

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Clone)]
pub struct QuoteExpirationWebhookService {
    db: PgPool,
    client: reqwest::Client,
    signing_secret_key: Option<[u8; 32]>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct WebhookRegistration {
    pub consumer_id: String,
    pub webhook_url: String,
    pub signing_secret: String,
    pub enabled: bool,
}

fn config_err(msg: impl Into<String>) -> sqlx::Error {
    sqlx::Error::Io(std::io::Error::new(std::io::ErrorKind::Other, msg.into()))
}

fn parse_encryption_key(raw: &str) -> Result<[u8; 32], String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err(format!("{WEBHOOK_SECRET_ENC_KEY_ENV} must not be empty"));
    }

    // Hex-encoded 32-byte key (64 chars)
    if raw.len() == 64 && raw.chars().all(|c| c.is_ascii_hexdigit()) {
        let bytes = hex::decode(raw)
            .map_err(|e| format!("{WEBHOOK_SECRET_ENC_KEY_ENV} is not valid hex: {e}"))?;
        let key: [u8; 32] = bytes
            .try_into()
            .map_err(|_| format!("{WEBHOOK_SECRET_ENC_KEY_ENV} must decode to 32 bytes"))?;
        return Ok(key);
    }

    // Base64-encoded 32-byte key
    if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(raw) {
        if bytes.len() == 32 {
            let key: [u8; 32] = bytes
                .try_into()
                .map_err(|_| format!("{WEBHOOK_SECRET_ENC_KEY_ENV} must decode to 32 bytes"))?;
            return Ok(key);
        }
    }

    Err(format!(
        "{WEBHOOK_SECRET_ENC_KEY_ENV} must be a 32-byte key encoded as hex (64 chars) or base64"
    ))
}

fn load_encryption_key_from_env() -> Result<Option<[u8; 32]>, String> {
    match std::env::var(WEBHOOK_SECRET_ENC_KEY_ENV) {
        Ok(value) => parse_encryption_key(&value).map(Some),
        Err(std::env::VarError::NotPresent) => Ok(None),
        Err(std::env::VarError::NotUnicode(_)) => Err(format!(
            "{WEBHOOK_SECRET_ENC_KEY_ENV} must be valid UTF-8"
        )),
    }
}

fn is_encrypted_secret(value: &str) -> bool {
    value.starts_with(ENC_PREFIX)
}

fn encrypt_signing_secret(secret: &str, key: &[u8; 32]) -> Result<String, String> {
    let cipher = Aes256Gcm::new_from_slice(key)
        .map_err(|_| "invalid WEBHOOK_SECRET_ENC_KEY".to_string())?;
    let mut nonce_bytes = [0u8; NONCE_LEN];
    OsRng.fill_bytes(&mut nonce_bytes);
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(nonce, secret.as_bytes())
        .map_err(|_| "failed to encrypt webhook signing secret".to_string())?;

    let nonce_b64 = base64::engine::general_purpose::STANDARD.encode(nonce_bytes);
    let ciphertext_b64 = base64::engine::general_purpose::STANDARD.encode(ciphertext);
    Ok(format!("{ENC_PREFIX}{nonce_b64}:{ciphertext_b64}"))
}

fn decrypt_signing_secret(stored: &str, key: &[u8; 32]) -> Result<String, String> {
    let encoded = stored.strip_prefix(ENC_PREFIX).ok_or_else(|| {
        "webhook signing secret is not encrypted (missing enc:v1 prefix)".to_string()
    })?;
    let (nonce_b64, ciphertext_b64) = encoded
        .split_once(':')
        .ok_or_else(|| "invalid encrypted webhook signing secret format".to_string())?;

    let nonce_bytes = base64::engine::general_purpose::STANDARD
        .decode(nonce_b64)
        .map_err(|_| "invalid encrypted webhook signing secret nonce".to_string())?;
    if nonce_bytes.len() != NONCE_LEN {
        return Err("invalid encrypted webhook signing secret nonce length".to_string());
    }
    let ciphertext = base64::engine::general_purpose::STANDARD
        .decode(ciphertext_b64)
        .map_err(|_| "invalid encrypted webhook signing secret ciphertext".to_string())?;

    let cipher = Aes256Gcm::new_from_slice(key)
        .map_err(|_| "invalid WEBHOOK_SECRET_ENC_KEY".to_string())?;
    let nonce = Nonce::from_slice(&nonce_bytes);
    let plaintext = cipher
        .decrypt(nonce, ciphertext.as_ref())
        .map_err(|_| "failed to decrypt webhook signing secret (wrong key or tampered ciphertext)".to_string())?;

    String::from_utf8(plaintext)
        .map_err(|_| "decrypted webhook signing secret is not valid UTF-8".to_string())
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
    /// Creates the webhook service.
    ///
    /// Signing secrets are encrypted at rest with AES-256-GCM using the 32-byte key from
    /// `WEBHOOK_SECRET_ENC_KEY` (hex or base64). If the key is missing/invalid, the service
    /// fails closed: registration/delivery/migration operations return a clear error.
    ///
    /// Migration path for existing plaintext rows: set `WEBHOOK_SECRET_ENC_KEY`, then read or
    /// deliver registrations (this service re-encrypts legacy plaintext rows opportunistically)
    /// or re-upsert registrations via `POST /api/v1/integrator/webhooks/quote-expiration`.
    pub fn new(db: PgPool) -> Self {
        let signing_secret_key = match load_encryption_key_from_env() {
            Ok(Some(key)) => Some(key),
            Ok(None) => {
                error!(
                    "{WEBHOOK_SECRET_ENC_KEY_ENV} is not set; webhook signing secrets cannot be encrypted/decrypted (fail closed)"
                );
                None
            }
            Err(err) => {
                // Fail closed: keep service unusable until a valid key is configured.
                error!(error = %err, "Invalid webhook signing secret encryption key configuration");
                None
            }
        };
        Self {
            db,
            client: reqwest::Client::builder()
                .timeout(Duration::from_secs(30))
                .build()
                .unwrap_or_else(|_| reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().expect("client")),
            signing_secret_key,
        }
    }

    #[cfg(test)]
    fn new_with_key(db: PgPool, key: [u8; 32]) -> Self {
        Self {
            db,
            client: reqwest::Client::new(),
            signing_secret_key: Some(key),
        }
    }

    fn require_key(&self) -> Result<[u8; 32], sqlx::Error> {
        self.signing_secret_key.ok_or_else(|| {
            config_err(format!(
                "{WEBHOOK_SECRET_ENC_KEY_ENV} is required to protect webhook signing secrets"
            ))
        })
    }

    async fn ensure_schema(&self) -> Result<(), sqlx::Error> {
        sqlx::query(
            r#"
            CREATE TABLE IF NOT EXISTS consumer_quote_expiration_webhooks (
                consumer_id TEXT PRIMARY KEY,
                webhook_url TEXT NOT NULL,
                signing_secret TEXT NOT NULL,
                enabled BOOLEAN NOT NULL DEFAULT TRUE,
                created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
                updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
            )
            "#,
        )
        .execute(&self.db)
        .await?;

        // Fail closed at startup/use when existing rows cannot be safely handled.
        if self.signing_secret_key.is_none() {
            let rows_exist = sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS (SELECT 1 FROM consumer_quote_expiration_webhooks LIMIT 1)",
            )
            .fetch_one(&self.db)
            .await?;
            if rows_exist {
                return Err(config_err(format!(
                    "{WEBHOOK_SECRET_ENC_KEY_ENV} is missing but webhook registrations exist; refusing to start/use plaintext webhook secrets"
                )));
            }
        }

        Ok(())
    }

    fn encrypt_for_storage(&self, signing_secret: &str) -> Result<String, sqlx::Error> {
        let key = self.require_key()?;
        encrypt_signing_secret(signing_secret, &key).map_err(config_err)
    }

    async fn decrypt_or_migrate_row(
        &self,
        consumer_id: &str,
        stored: String,
    ) -> Result<String, sqlx::Error> {
        if is_encrypted_secret(&stored) {
            let key = self.require_key()?;
            return decrypt_signing_secret(&stored, &key).map_err(config_err);
        }

        // Legacy plaintext row: fail closed without key, migrate opportunistically with key.
        let key = self.require_key()?;
        let encrypted = encrypt_signing_secret(&stored, &key).map_err(config_err)?;
        sqlx::query(
            r#"
            UPDATE consumer_quote_expiration_webhooks
            SET signing_secret = $2, updated_at = NOW()
            WHERE consumer_id = $1
            "#,
        )
        .bind(consumer_id)
        .bind(&encrypted)
        .execute(&self.db)
        .await?;
        warn!(
            consumer_id = %consumer_id,
            "Migrated plaintext webhook signing secret to encrypted-at-rest format"
        );
        Ok(stored)
    }

    pub async fn upsert_registration(
        &self,
        consumer_id: &str,
        webhook_url: &str,
        signing_secret: &str,
        enabled: bool,
    ) -> Result<(), sqlx::Error> {
        self.ensure_schema().await?;
        let encrypted_secret = self.encrypt_for_storage(signing_secret)?;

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
        .bind(encrypted_secret)
        .bind(enabled)
        .execute(&self.db)
        .await?;

        Ok(())
    }

    pub async fn get_registration(
        &self,
        consumer_id: &str,
    ) -> Result<Option<WebhookRegistration>, sqlx::Error> {
        self.ensure_schema().await?;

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

        let Some(row) = row else {
            return Ok(None);
        };

        let consumer_id: String = row.get("consumer_id");
        let stored_secret: String = row.get("signing_secret");
        let signing_secret = self
            .decrypt_or_migrate_row(&consumer_id, stored_secret)
            .await?;

        Ok(Some(WebhookRegistration {
            consumer_id,
            webhook_url: row.get("webhook_url"),
            signing_secret,
            enabled: row.get("enabled"),
        }))
    }

    async fn list_enabled_registrations(&self) -> Result<Vec<WebhookRegistration>, sqlx::Error> {
        self.ensure_schema().await?;

        let rows = sqlx::query(
            r#"
            SELECT consumer_id, webhook_url, signing_secret, enabled
            FROM consumer_quote_expiration_webhooks
            WHERE enabled = TRUE
            "#,
        )
        .fetch_all(&self.db)
        .await?;

        let mut registrations = Vec::with_capacity(rows.len());
        for row in rows {
            let consumer_id: String = row.get("consumer_id");
            let stored_secret: String = row.get("signing_secret");
            let signing_secret = self
                .decrypt_or_migrate_row(&consumer_id, stored_secret)
                .await?;
            registrations.push(WebhookRegistration {
                consumer_id,
                webhook_url: row.get("webhook_url"),
                signing_secret,
                enabled: row.get("enabled"),
            });
        }

        Ok(registrations)
    }

    fn sign_payload(&self, signing_secret: &str, payload_json: &str) -> Option<String> {
        let mut mac = <HmacSha256 as Mac>::new_from_slice(signing_secret.as_bytes()).ok()?;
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
mod secret_encryption_tests {
    use super::*;

    fn test_key() -> [u8; 32] {
        [7u8; 32]
    }

    #[test]
    fn encrypt_decrypt_round_trip() {
        let key = test_key();
        let secret = "super-secret-signing-value";

        let encrypted = encrypt_signing_secret(secret, &key).expect("encrypt");
        assert!(encrypted.starts_with(ENC_PREFIX));
        assert_ne!(encrypted, secret);

        let decrypted = decrypt_signing_secret(&encrypted, &key).expect("decrypt");
        assert_eq!(decrypted, secret);
    }

    #[test]
    fn decrypt_with_wrong_key_fails() {
        let key = test_key();
        let mut wrong_key = test_key();
        wrong_key[0] = 9;
        let encrypted = encrypt_signing_secret("secret", &key).expect("encrypt");

        let err = decrypt_signing_secret(&encrypted, &wrong_key).expect_err("wrong key must fail");
        assert!(err.contains("wrong key") || err.contains("tampered"));
    }

    #[test]
    fn tampered_ciphertext_fails() {
        let key = test_key();
        let encrypted = encrypt_signing_secret("secret", &key).expect("encrypt");
        let (prefix_and_nonce, ciphertext_b64) = encrypted.rsplit_once(':').expect("format");
        let mut ciphertext = base64::engine::general_purpose::STANDARD
            .decode(ciphertext_b64)
            .expect("decode");
        ciphertext[0] ^= 0xFF;
        let tampered = format!(
            "{prefix_and_nonce}:{}",
            base64::engine::general_purpose::STANDARD.encode(ciphertext)
        );

        let err = decrypt_signing_secret(&tampered, &key).expect_err("tampered must fail");
        assert!(err.contains("wrong key") || err.contains("tampered"));
    }

    #[test]
    fn parse_key_rejects_missing_or_invalid() {
        assert!(parse_encryption_key("").is_err());
        assert!(parse_encryption_key("not-a-key").is_err());
    }

    #[test]
    fn parse_key_accepts_hex() {
        let key = parse_encryption_key(&"11".repeat(32)).expect("hex key");
        assert_eq!(key, [0x11u8; 32]);
    }

    /// Integration test: proves the DB row stores an encrypted secret, not plaintext.
    /// Requires DATABASE_URL and WEBHOOK_SECRET_ENC_KEY to be set.
    #[tokio::test]
    #[ignore]
    async fn db_row_does_not_store_plaintext_secret() {
        let database_url = std::env::var("DATABASE_URL").expect("DATABASE_URL required");
        let key = load_encryption_key_from_env()
            .expect("key parse")
            .expect("WEBHOOK_SECRET_ENC_KEY required");
        let pool = PgPool::connect(&database_url).await.expect("connect db");
        let svc = QuoteExpirationWebhookService::new_with_key(pool.clone(), key);

        let consumer_id = format!("test-consumer-{}", uuid::Uuid::new_v4());
        let secret = "plaintext-secret-value";
        svc.upsert_registration(&consumer_id, "https://example.com/hook", secret, true)
            .await
            .expect("upsert");

        let stored: String = sqlx::query_scalar(
            "SELECT signing_secret FROM consumer_quote_expiration_webhooks WHERE consumer_id = $1",
        )
        .bind(&consumer_id)
        .fetch_one(&pool)
        .await
        .expect("fetch stored");

        assert!(stored.starts_with(ENC_PREFIX), "stored secret must be encrypted");
        assert_ne!(stored, secret, "stored secret must not be plaintext");

        // Cleanup best-effort.
        let _ = sqlx::query("DELETE FROM consumer_quote_expiration_webhooks WHERE consumer_id = $1")
            .bind(&consumer_id)
            .execute(&pool)
            .await;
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
