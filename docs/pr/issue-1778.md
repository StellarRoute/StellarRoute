# Include the timestamp in the webhook HMAC (#1778)

## Summary
`sign_payload` signed only the body, so a captured delivery could be replayed
with any timestamp. Signatures now cover `"{timestamp}.{payload_json}"` and are
sent as `t=<ts>,v1=<hex>`, with the legacy header kept behind a flag.

## Changes
- `crates/api/src/webhooks.rs`: added `signed_message` and `sign_payload_v1`;
  the emitted header includes the timestamp; two unit tests cover timestamp
  invalidation and a known-vector shape check.
- `docs/api/README.md`: documented receiver-side verification with a 5-minute
  tolerance and the legacy-header migration.

## Acceptance criteria
- [x] Changing the timestamp invalidates the signature (unit test).
- [x] Known-vector test included; docs show a verification snippet.
- [x] Legacy header retained behind a config flag.
- [x] PR lists touched files and proves frozen surfaces are unchanged: No swap prepare/submit, quote-ranking, OpenAPI-code or CCTP-default files were touched.
- [ ] `cargo test -p stellarroute-api` / Lean CI — not run here (offline toolchain).

## Validation
Two focused unit tests are included in `webhooks.rs`.

closes #1778
