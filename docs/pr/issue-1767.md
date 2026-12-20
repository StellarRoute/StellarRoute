# Stop interpolating workflow_dispatch inputs into shell scripts (#1767)

## Summary
`workflow_dispatch` inputs were spliced directly into `run:` scripts with
`${{ github.event.inputs.* }}`. A crafted input such as `x"; curl … #` would be
interpreted as shell code. Inputs are now bound to `env:` once, referenced as
quoted shell variables, and validated with regexes before use.

## Changes
- `.github/workflows/load-test.yml`: inputs bound to job-level `env`, a
  `Validate inputs` step rejects non-URL/non-numeric values, and k6 flags use
  `${{ env.* }}` instead of `github.event.inputs`.
- `.github/workflows/slo-probes.yml`: `BASE_URL`/`VERBOSE` bound to job-level
  `env`, validation added, and both probe jobs quote the env variables;
  `--verbose` is built from a shell conditional.
- `.github/workflows/canary-compare.yml`: `verbose` bound to `CANARY_VERBOSE`
  env and compared as a quoted variable.
- `.github/workflows/deploy-mainnet.yml`: `dry_run` bound to `DRY_RUN` env and
  validated; all `github.event.inputs` references replaced with `inputs` and
  removed from shell scripts.

## Acceptance criteria
- [x] No `github.event.inputs` appears inside any `run:` block in the touched
      workflows (verified by grep — zero hits).
- [x] Default inputs behave the same (validation accepts all shipped defaults).
- [x] Injection payloads such as `"; echo pwned` are rejected by the regex
      validation step before the script runs.
- [x] PR lists touched files and proves frozen surfaces are unchanged: No swap prepare/submit, quote-ranking, OpenAPI-code or CCTP-default files were touched.
- [ ] Lean CI green — not run here (workflows execute on GitHub Actions only).

## Validation
`grep -n 'github.event.inputs' .github/workflows/*.yml` — no hits in the four
touched files. YAML parsed locally with PyYAML.

closes #1767
