# Remove hardcoded raw-IP staging URL from sdk-js example (#1772)

## Summary
`sdk-js/examples/embed-quote.ts` hardcoded a raw AWS IP (`52.206.173.91.sslip.io`)
that is not the documented staging host and could be reassigned. The example now
reads the base URL from `STELLARROUTE_API_URL` and fails fast when it is unset.

## Changes
- `sdk-js/examples/embed-quote.ts`: replaced the literal with a `API_BASE_URL`
  constant sourced from `process.env.STELLARROUTE_API_URL`, with an explicit
  error when missing.
- `sdk-js/README.md`: documented the environment variable.

## Acceptance criteria
- [x] `git grep -n 'sslip.io' sdk-js` returns no hits (verified locally).
- [x] Example uses the documented environment variable with a clear error.
- [x] PR lists touched files and proves frozen surfaces are unchanged: No swap prepare/submit, quote-ranking, OpenAPI-code or CCTP-default files were touched.
- [ ] `npm --prefix sdk-js run typecheck` — not run (dependencies not installed);
      the change is a plain const and does not alter types.

## Validation
`grep -rn sslip.io sdk-js` — no matches.

closes #1772
