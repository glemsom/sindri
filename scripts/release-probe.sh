#!/usr/bin/env bash
set -euo pipefail

repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
cd "$repo"
artefact=${CARGO_TARGET_DIR:-$repo/target}/release/sindri
if ! cargo build --release --package sindri; then
  echo 'FAIL release: native release build failed'
  exit 1
fi
if [[ ! -x $artefact ]] || ! "$artefact" --version; then
  echo 'FAIL release: artefact cannot run in its managed native runtime'
  exit 1
fi
if ! cargo test --release --package sindri-core --test run; then
  echo 'FAIL release: launch shell regressions failed'
  exit 1
fi
echo 'release: ok (managed native runtime; no standalone portability claim)'
