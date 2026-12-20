#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BASE="$(basename "$ROOT")"
OUT="$ROOT/../${BASE}_source.tar.gz"

tar -czf "$OUT" -C "$(dirname "$ROOT")" \
  --exclude="$BASE/target" \
  --exclude="$BASE/dist" \
  --exclude="$BASE/.git" \
  --exclude="$BASE/Cargo.lock.backup" \
  "$BASE"

echo "Created $OUT"
