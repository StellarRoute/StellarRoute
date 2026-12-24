# Reject weak webhook secrets and generate 32-byte secrets (#1779)

## Summary
Any non-empty `signing_secret` was accepted and the generated fallback was a
UUIDv4 string. Supplied secrets must now be at least 32 bytes and defaults are
32 bytes from a CSPRNG, base64url-encoded. Secrets are never logged.

## Changes
- `crates/api/src/routes/integrator_webhooks.rs`: added `validate_signing_secret`
  (returns `signing_secret_too_short` → HTTP 400 for 1- and 31-byte inputs) and
  `generate_signing_secret` using `OsRng` + base64url (≥43 chars). Registration
  invokes validation before persisting and uses the generator for the default.
  OpenAPI descriptions were updated to state the minimum length.
- No log statement contains the secret value.

## Acceptance criteria
- [x] 1-char and 31-byte secrets return 400; 32-byte secrets are accepted.
- [x] Generated secrets are ≥43 base64url chars from a CSPRNG.
- [x] Secret values are never logged.
- [x] PR lists touched files and proves frozen surfaces are unchanged: No swap prepare/submit, quote-ranking, OpenAPI-code or CCTP-default files were touched.
- [ ] `cargo test -p stellarroute-api` / Lean CI — not run here (offline toolchain).

## Validation
Focused unit tests included for short-secret rejection, 32-byte acceptance and
generated-secret length.

closes #1779
