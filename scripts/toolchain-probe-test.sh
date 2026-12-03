#!/usr/bin/env bash
set -euo pipefail

repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
work=$(mktemp -d "${TMPDIR:-/dev/shm}/native-toolchain-test.XXXXXX") || exit 1
trap 'rm -rf "$work"' EXIT
mkdir "$work/bin"
cat >"$work/bin/cargo" <<'SH'
#!/bin/bash
printf '%s\n' "$*" >>"$CALLS"
exit "${CARGO_STATUS:-0}"
SH
chmod +x "$work/bin/cargo"
export CALLS="$work/calls"
PATH="$work/bin:$PATH" bash "$repo/scripts/toolchain-probe.sh" >"$work/output"
grep -q 'check --package sindri-core' "$CALLS"
! grep -qE 'musl|zigbuild|--features' "$CALLS"
if PATH="$work/bin:$PATH" CARGO_STATUS=1 bash "$repo/scripts/toolchain-probe.sh" >"$work/output" 2>&1; then
  echo 'FAIL toolchain: native build failure was accepted'; exit 1
fi
grep -q 'FAIL toolchain:' "$work/output"
echo 'toolchain probe tests: ok'
