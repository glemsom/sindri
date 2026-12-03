#!/usr/bin/env bash
set -euo pipefail

repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
cd "$repo"
if ! cargo check --package sindri-core; then
  echo 'FAIL toolchain: native Bash/header/compiler build failed'
  exit 1
fi
echo 'toolchain tier: ok (native Bash development installation)'
