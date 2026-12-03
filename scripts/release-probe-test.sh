#!/usr/bin/env bash
set -euo pipefail

repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
work=$(mktemp -d "${TMPDIR:-/dev/shm}/native-release-test.XXXXXX") || exit 1
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/bin" "$work/target/release"
cat >"$work/bin/cargo" <<'SH'
#!/bin/bash
printf '%s\n' "$*" >>"$CALLS"
case $1 in
  build) exit "${BUILD_STATUS:-0}" ;;
  test) exit "${TEST_STATUS:-0}" ;;
  *) exit 1 ;;
esac
SH
cat >"$work/target/release/sindri" <<'SH'
#!/bin/bash
printf 'sindri native\n'
exit "${RUNTIME_STATUS:-0}"
SH
chmod +x "$work/bin/cargo" "$work/target/release/sindri"
export CALLS="$work/calls" CARGO_TARGET_DIR="$work/target"
run() { PATH="$work/bin:$PATH" bash "$repo/scripts/release-probe.sh" >"$work/output" 2>&1; }
run
grep -q 'build --release --package sindri' "$CALLS"
grep -q 'test --release --package sindri-core --test run' "$CALLS"
! grep -qE 'musl|zigbuild|--features' "$CALLS"
for failure in BUILD_STATUS TEST_STATUS RUNTIME_STATUS; do
  export "$failure=1"
  if run; then echo "FAIL release: accepted $failure"; exit 1; fi
  grep -q 'FAIL release:' "$work/output"
  unset "$failure"
done
rm "$CARGO_TARGET_DIR/release/sindri"
if run; then echo 'FAIL release: accepted missing artefact'; exit 1; fi
echo 'release probe tests: ok'
