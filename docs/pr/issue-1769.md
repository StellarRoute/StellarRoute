# Cancel superseded PR runs with concurrency groups (#1769)

## Summary
Only the staging workflows defined `concurrency`, so pushing several commits to
a PR ran the full Rust + frontend matrix multiple times. CI and benchmark
workflows now share a per-workflow/per-ref group that cancels in-progress runs
only for pull requests — `main` and deploy runs are never cancelled.

## Changes
- `.github/workflows/ci.yml`, `gas-benchmarks.yml`, `routing-benchmarks.yml`,
  `soroban-static-analysis.yml`: added
  `concurrency: { group: ${{ github.workflow }}-${{ github.ref }},
  cancel-in-progress: ${{ github.event_name == 'pull_request' }} }`.

## Acceptance criteria
- [x] A new push to a PR cancels the previous run of the same workflow/ref.
- [x] `main` runs are never cancelled (`cancel-in-progress` is false for pushes).
- [x] PR lists touched files and proves frozen surfaces are unchanged: No swap prepare/submit, quote-ranking, OpenAPI-code or CCTP-default files were touched.
- [ ] Two-push cancellation proof / Lean CI — not run here (GitHub Actions only).

## Validation
Parsed all four workflows with PyYAML and confirmed the `concurrency` block.

closes #1769
