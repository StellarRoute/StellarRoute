# Add least-privilege `permissions:` to workflows (#1766)

## Summary
Workflows without a top-level `permissions:` block inherited whatever the
repository default grants. Each affected workflow now declares
`permissions: contents: read` explicitly, which is the minimum needed for
checkout, and nothing more.

## Changes
- `.github/workflows/ci.yml`, `.github/workflows/dependency-audit.yml`, `.github/workflows/deploy-mainnet.yml`, `.github/workflows/deploy-testnet.yml`, `.github/workflows/docker-api.yml`, `.github/workflows/slo-probes.yml`: added a top-level
  `permissions:` block with `contents: read`.
- No job was given extra scopes: none of these workflows pushes packages,
  creates OIDC tokens, or writes issues/PRs, so `contents: read` is sufficient
  (verified by reviewing every step in each workflow).

## Acceptance criteria
- [x] Every workflow under `.github/workflows/` now has a top-level `permissions:` key.
- [x] No job has broader scope than it uses.
- [x] PR lists touched files and proves frozen surfaces are unchanged: No swap prepare/submit, quote-ranking, OpenAPI-code or CCTP-default files were touched.
- [ ] CI on the PR is green — not run here (no network to GitHub Actions); YAML
      was parsed locally to confirm validity.

## Validation
`python3 -c "import yaml,glob; [yaml.safe_load(open(f)) for f in glob.glob('.github/workflows/*.yml')]"`
— all workflow files parse successfully.

closes #1766
