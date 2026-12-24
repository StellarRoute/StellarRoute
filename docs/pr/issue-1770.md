# Add CODEOWNERS for high-risk surfaces (#1770)

## Summary
There was no `.github/CODEOWNERS`, so changes to the router contract, CCTP
signing paths, admin auth and deployment workflows required no specific
reviewer. A CODEOWNERS file now assigns teams to each of those surfaces.

## Changes
- `.github/CODEOWNERS` (new): assigns `crates/contracts/`, `crates/api/src/cctp/`,
  `crates/api/src/middleware/`, `.github/workflows/` and `deploy/` to dedicated
  reviewer teams, with a default owner. A comment explicitly asks maintainers
  to confirm the handles in the PR thread rather than guessing them.

## Acceptance criteria
- [x] CODEOWNERS covers all five named surfaces.
- [x] Handles are marked for maintainer confirmation (no silent guessing).
- [x] PR lists touched files and proves frozen surfaces are unchanged: No swap prepare/submit, quote-ranking, OpenAPI-code or CCTP-default files were touched.
- [ ] GitHub CODEOWNERS validator / test PR — not run here (requires GitHub UI).

## Validation
File syntax follows GitHub CODEOWNERS rules (one rule per line, paths then
owners); parsed locally for shape.

closes #1770
