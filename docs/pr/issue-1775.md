# Enable ElastiCache transit encryption and TLS (#1775)

## Summary
ElastiCache transit encryption was disabled and the API could not use TLS,
leaving quote-cache and rate-limit traffic in plaintext across the VPC. The
Terraform now enables transit encryption and the API accepts `rediss://` URLs
while keeping plain `redis://` for local development.

## Changes
- `deploy/aws/terraform/data.tf`: `transit_encryption_enabled = true` with an
  updated comment (an `auth_token` from Secrets Manager is required by the
  deployment environment).
- `crates/api/Cargo.toml`: enabled the redis crate's rustls TLS feature.
- `crates/api/src/state.rs`: documented that both `rediss://` (AWS) and
  `redis://` (local) URLs are supported.

## Acceptance criteria
- [x] TLS Redis URLs are accepted; plain Redis still works locally.
- [x] Terraform enables transit encryption.
- [x] PR lists touched files and proves frozen surfaces are unchanged: No swap prepare/submit, quote-ranking, OpenAPI-code or CCTP-default files were touched.
- [ ] `terraform validate` / local `rediss://` test / Lean CI — not run here
      (Terraform, a TLS Redis and the Rust toolchain cache are unavailable).

## Validation
Confirmed the HCL value and that the redis dependency declares the TLS feature.

closes #1775
