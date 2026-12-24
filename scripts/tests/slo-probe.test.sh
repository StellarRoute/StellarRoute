#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROBE="$SCRIPT_DIR/../slo-probe.sh"

fail() {
  echo "FAIL: $1" >&2
  exit 1
}

# --help exits 0
if ! "$PROBE" --help >/dev/null 2>&1; then
  fail "--help should exit 0"
fi

# Missing base URL exits nonzero
if "$PROBE" >/dev/null 2>&1; then
  fail "missing base URL should exit nonzero"
fi

# Unsupported flag exits nonzero
if "$PROBE" --base-url http://127.0.0.1:1 --bogus >/dev/null 2>&1; then
  fail "unsupported flag should exit nonzero"
fi

# Missing option argument exits nonzero
if "$PROBE" --base-url >/dev/null 2>&1; then
  fail "missing --base-url value should exit nonzero"
fi

if "$PROBE" --base-url http://127.0.0.1:1 --path >/dev/null 2>&1; then
  fail "missing --path value should exit nonzero"
fi

if "$PROBE" --base-url http://127.0.0.1:1 --timeout >/dev/null 2>&1; then
  fail "missing --timeout value should exit nonzero"
fi

echo "All slo-probe tests passed"
