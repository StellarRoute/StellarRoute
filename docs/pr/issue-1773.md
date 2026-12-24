# Bind local Postgres and Redis to 127.0.0.1 (#1773)

## Summary
`docker-compose.yml` published PostgreSQL and Redis on every host interface
with a fixed dev password and an unauthenticated Redis. Both ports are now
bound to loopback only, so only the local machine can reach them; internal
container networking and the wait script are unaffected.

## Changes
- `docker-compose.yml`: `"5432:5432"` → `"127.0.0.1:5432:5432"` and
  `"6379:6379"` → `"127.0.0.1:6379:6379"`.
- `docs/development/SETUP.md`: documented the loopback binding, why it matters,
  and how to verify with `ss -ltn`.

## Acceptance criteria
- [x] Both mappings use the `127.0.0.1` prefix.
- [x] The change is documented in SETUP.md.
- [x] PR lists touched files and proves frozen surfaces are unchanged: No swap prepare/submit, quote-ranking, OpenAPI-code or CCTP-default files were touched.
- [ ] `docker compose up -d` / `ss -ltn` / wait script — not run here (Docker
      unavailable); the script uses service names on the internal network and
      does not depend on the published host interface.

## Validation
Parsed `docker-compose.yml` with PyYAML and confirmed both port mappings.

closes #1773
