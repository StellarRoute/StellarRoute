# StellarRoute API Documentation

This section collects the API reference and integration docs for StellarRoute.

- `routes_endpoint.md` — REST API endpoints for quote, orderbook, and route requests.
- `contract-registry.md` — read-only contract version and WASM hash lookup endpoints.
- `websocket.md` — WebSocket quote stream API and real-time subscription details.
- `versioning.md` — API versioning strategy and supported release behavior.
- `versioning-policy.md` — version lifecycle policy for breaking and non-breaking changes.
- `error_taxonomy.md` — standardized API error codes and response formats.
- `v1-migration-guide.md` — migration guidance for API v1 compatibility and upgrades.
- `openapi.yaml` — OpenAPI schema for the REST API.
- `integrator-go-live.md` — go-live checklist for wallets/dApps embedding quotes (quote-only and swap-embed paths).
- `cctp-v2-contract.md` — Circle CCTP v2 bridge HTTP contract (`/api/v2/bridge/cctp/*`).
- Signed-live proof: [`../cctp/signed-live-stellar-to-sepolia.md`](../cctp/signed-live-stellar-to-sepolia.md).

## Verifying webhook signatures

Deliveries send `x-stellarroute-signature: t=<unix_ts>,v1=<hex>`. Compute
`HMAC-SHA256(secret, "<t>.<raw body>")` and compare it to `v1` in constant time.
Reject timestamps outside a 5-minute tolerance window to prevent replay. The
legacy `sha256=<hex>` header (body-only signature) remains available for one
release behind a configuration flag; migrate receivers to the `t=,v1=` header.
