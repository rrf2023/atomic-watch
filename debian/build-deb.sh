#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
command -v cargo >/dev/null || { echo "cargo is required" >&2; exit 1; }
cargo build --release
STAGE="$ROOT/dist/package-root"
rm -rf "$STAGE"
install -Dm755 target/release/atomic-watch "$STAGE/usr/bin/atomic-watch"
install -Dm644 debian/atomic-watch.desktop "$STAGE/usr/share/applications/atomic-watch.desktop"
install -Dm644 assets/atomic-watch.svg "$STAGE/usr/share/icons/hicolor/scalable/apps/atomic-watch.svg"
install -Dm644 debian/control "$STAGE/DEBIAN/control"
mkdir -p "$ROOT/dist"
chmod 0755 "$STAGE/DEBIAN"
dpkg-deb --root-owner-group --build "$STAGE" "$ROOT/dist/atomic-watch_0.2.1_amd64.deb"
echo "Created dist/atomic-watch_0.2.1_amd64.deb"
