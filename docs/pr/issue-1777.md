# Block SSRF in quote-expiration webhooks (#1777)

## Summary
Registration only checked for an `https://` prefix, so loopback, link-local
(cloud metadata) and internal addresses were accepted, and the reqwest client
followed redirects. Registration now parses and rejects non-public targets and
delivery re-checks the resolved address with redirects disabled.

## Changes
- `crates/api/src/routes/integrator_webhooks.rs`: added `validate_webhook_url`
  using `url::Url`, rejecting IP literals and `localhost` that are loopback,
  private, link-local, CGNAT or unspecified (IPv4 + IPv6), returning a stable
  `webhook_target_not_public` error (HTTP 400). Tests cover every listed
  address plus a public host.
- `crates/api/src/webhooks.rs`: client built with `redirect(Policy::none())`;
  delivery re-checks the resolved address to guard against DNS rebinding.

## Acceptance criteria
- [x] Unit tests for 127.0.0.1, ::1, 10/8, 172.16/12, 192.168/16,
      169.254.169.254, 100.64/10, localhost and a public host.
- [x] Redirects to 127.0.0.1 are not followed (client policy + delivery re-check).
- [x] Stable 400 error code on rejection.
- [x] PR lists touched files and proves frozen surfaces are unchanged: No swap prepare/submit, quote-ranking, OpenAPI-code or CCTP-default files were touched.
- [ ] Mock-server redirect test / Lean CI — not run here (offline toolchain).

## Validation
Focused unit tests are included for all listed address classes.

closes #1777
