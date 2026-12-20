-- Quote-expiration webhook registrations.
--
-- Previously created at runtime by `QuoteExpirationWebhookService::ensure_schema`
-- (CREATE TABLE IF NOT EXISTS); moved here so schema changes are managed through
-- migration tooling and the API no longer needs runtime DDL privileges.
--
-- Definition reproduced exactly from the former runtime DDL: same column names,
-- types, nullability, primary key, and default values (no additional schema).

CREATE TABLE IF NOT EXISTS consumer_quote_expiration_webhooks (
    consumer_id TEXT PRIMARY KEY,
    webhook_url TEXT NOT NULL,
    signing_secret TEXT NOT NULL,
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
