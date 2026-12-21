#!/bin/sh
# The checks CI runs (.github/workflows/ci.yml runs this file), so `make check` and
# `make release` run exactly the same ones.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

# The app bundles the pinned cloudflared; the script checks both checksums.
sh scripts/fetch-cloudflared.sh
npm ci
npm run build
# The window tests: the React window against Tauri's IPC mocks, type-checked first.
npm test
cd src-tauri
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
