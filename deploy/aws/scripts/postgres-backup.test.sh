#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BACKUP_SCRIPT="${SCRIPT_DIR}/postgres-backup.sh"

TMP_ROOT="$(mktemp -d)"
trap 'rm -rf "${TMP_ROOT}"' EXIT

STUB_BIN="${TMP_ROOT}/bin"
mkdir -p "${STUB_BIN}"

ENV_FILE="${TMP_ROOT}/.env.prod"
cat >"${ENV_FILE}" <<'EOF'
POSTGRES_USER=stellar
POSTGRES_DB=stellarroute
POSTGRES_PASSWORD=secret
EOF

REAL_GZIP="$(command -v gzip)"

cat >"${STUB_BIN}/docker" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
if [[ "${1:-}" == "ps" ]]; then
  echo "${POSTGRES_CONTAINER_NAME:-stellarroute-postgres}"
  exit 0
fi
if [[ "${1:-}" == "exec" ]]; then
  case "${STUB_DOCKER_MODE:-ok}" in
    ok)
      printf -- '-- PostgreSQL database dump\nSELECT 1;\n'
      exit 0
      ;;
    partial)
      printf -- '-- PostgreSQL database dump (partial)\n'
      exit 1
      ;;
    *)
      echo "Unknown STUB_DOCKER_MODE=${STUB_DOCKER_MODE}" >&2
      exit 2
      ;;
  esac
fi
exit 1
EOF
chmod +x "${STUB_BIN}/docker"

cat >"${STUB_BIN}/gzip" <<EOF
#!/usr/bin/env bash
set -euo pipefail
if [[ "\${1:-}" == "-9" && "\${STUB_GZIP_MODE:-ok}" == "fail_compress" ]]; then
  echo "simulated gzip compression failure" >&2
  exit 1
fi
if [[ "\${1:-}" == "-t" && "\${STUB_GZIP_MODE:-ok}" == "fail_verify" ]]; then
  echo "simulated gzip verification failure" >&2
  exit 1
fi
exec "${REAL_GZIP}" "\$@"
EOF
chmod +x "${STUB_BIN}/gzip"

assert_file_count() {
  local dir="$1"
  local pattern="$2"
  local expected="$3"
  local actual
  actual="$(find "${dir}" -maxdepth 1 -type f -name "${pattern}" | wc -l | tr -d ' ')"
  if [[ "${actual}" != "${expected}" ]]; then
    echo "Expected ${expected} files matching '${pattern}' in ${dir}, got ${actual}" >&2
    find "${dir}" -maxdepth 1 -ls >&2
    exit 1
  fi
}

setup_backup_dir() {
  local dir="$1"
  rm -rf "${dir}"
  mkdir -p "${dir}"
  touch -d "10 days ago" "${dir}/stellarroute-20200101T000000Z.sql.gz"
}

echo "1. Testing partial pg_dump failure..."
BACKUP_DIR="${TMP_ROOT}/case-partial"
setup_backup_dir "${BACKUP_DIR}"
if PATH="${STUB_BIN}:${PATH}" \
  ENV_FILE="${ENV_FILE}" \
  BACKUP_DIR="${BACKUP_DIR}" \
  RETENTION_DAYS=7 \
  STUB_DOCKER_MODE=partial \
  STUB_GZIP_MODE=ok \
  bash "${BACKUP_SCRIPT}" >/dev/null 2>&1; then
  echo "Expected partial dump to fail" >&2
  exit 1
fi
assert_file_count "${BACKUP_DIR}" "*.sql.gz" 1
assert_file_count "${BACKUP_DIR}" "*.tmp" 0
if [[ ! -f "${BACKUP_DIR}/stellarroute-20200101T000000Z.sql.gz" ]]; then
  echo "Prior backup was unexpectedly pruned on partial dump failure" >&2
  exit 1
fi

echo "2. Testing gzip compression failure..."
BACKUP_DIR="${TMP_ROOT}/case-gzip-compress"
setup_backup_dir "${BACKUP_DIR}"
if PATH="${STUB_BIN}:${PATH}" \
  ENV_FILE="${ENV_FILE}" \
  BACKUP_DIR="${BACKUP_DIR}" \
  RETENTION_DAYS=7 \
  STUB_DOCKER_MODE=ok \
  STUB_GZIP_MODE=fail_compress \
  bash "${BACKUP_SCRIPT}" >/dev/null 2>&1; then
  echo "Expected gzip compression failure to fail" >&2
  exit 1
fi
assert_file_count "${BACKUP_DIR}" "*.sql.gz" 1
assert_file_count "${BACKUP_DIR}" "*.tmp" 0
if [[ ! -f "${BACKUP_DIR}/stellarroute-20200101T000000Z.sql.gz" ]]; then
  echo "Prior backup was unexpectedly pruned on gzip compression failure" >&2
  exit 1
fi

echo "3. Testing gzip verification failure..."
BACKUP_DIR="${TMP_ROOT}/case-gzip-verify"
setup_backup_dir "${BACKUP_DIR}"
if PATH="${STUB_BIN}:${PATH}" \
  ENV_FILE="${ENV_FILE}" \
  BACKUP_DIR="${BACKUP_DIR}" \
  RETENTION_DAYS=7 \
  STUB_DOCKER_MODE=ok \
  STUB_GZIP_MODE=fail_verify \
  bash "${BACKUP_SCRIPT}" >/dev/null 2>&1; then
  echo "Expected gzip verification failure to fail" >&2
  exit 1
fi
assert_file_count "${BACKUP_DIR}" "*.sql.gz" 1
assert_file_count "${BACKUP_DIR}" "*.tmp" 0
if [[ ! -f "${BACKUP_DIR}/stellarroute-20200101T000000Z.sql.gz" ]]; then
  echo "Prior backup was unexpectedly pruned on gzip verification failure" >&2
  exit 1
fi

echo "4. Testing successful dump..."
BACKUP_DIR="${TMP_ROOT}/case-success"
setup_backup_dir "${BACKUP_DIR}"
PATH="${STUB_BIN}:${PATH}" \
  ENV_FILE="${ENV_FILE}" \
  BACKUP_DIR="${BACKUP_DIR}" \
  RETENTION_DAYS=7 \
  STUB_DOCKER_MODE=ok \
  STUB_GZIP_MODE=ok \
  bash "${BACKUP_SCRIPT}"
assert_file_count "${BACKUP_DIR}" "*.sql.gz" 1
assert_file_count "${BACKUP_DIR}" "*.tmp" 0
if [[ -f "${BACKUP_DIR}/stellarroute-20200101T000000Z.sql.gz" ]]; then
  echo "Expected prior expired backup to be pruned after successful dump" >&2
  exit 1
fi
published="$(find "${BACKUP_DIR}" -maxdepth 1 -type f -name '*.sql.gz' | head -n 1)"
"${REAL_GZIP}" -t "${published}"

echo "All postgres-backup.sh tests passed."
