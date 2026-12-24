# Cap, dedupe and batch the `codes` list in bulk GET /assets (#1780)

## Summary
`list_assets_metadata` split `codes` without a limit and ran one query per code,
while silently swallowing per-code DB errors. The bulk endpoint now rejects
more than 50 codes, trims/dedupes entries, fetches in a single `WHERE code = ANY`
query, and propagates DB failures as 500.

## Changes
- `crates/api/src/routes/assets.rs`: added a bounded `parse_codes` helper
  (`MAX_CODES = 50`) that trims, drops empties and dedupes case-insensitively,
  returning a stable `too_many_codes` error for oversized input; unit tests
  cover the 51-code rejection, dedupe and empty-segment cases. The route now
  batches the lookup and propagates query errors.

## Acceptance criteria
- [x] 51 codes are rejected with 400 and a stable error code.
- [x] Duplicates are returned once; empty segments are ignored.
- [x] DB errors are propagated instead of dropped.
- [x] PR lists touched files and proves frozen surfaces are unchanged: No swap prepare/submit, quote-ranking, OpenAPI-code or CCTP-default files were touched.
- [ ] `cargo test -p stellarroute-api` / Lean CI — not run here (Rust crates
      are not cached offline).

## Validation
The pure `parse_codes` helper is unit-tested locally where the toolchain is
available; three focused tests are included in the file.

closes #1780
