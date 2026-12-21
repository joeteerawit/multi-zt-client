#!/bin/sh
# make e2e: builds the e2e debug builds (e2e/build.sh), then drives the real app through its
# windows, one test file at a time. Set E2E_SKIP_BUILD=1 to reuse the last builds.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
: "${CARGO_TARGET_DIR:=$root/src-tauri/target}"
export CARGO_TARGET_DIR

if [ "${E2E_SKIP_BUILD:-}" != 1 ]; then
  sh e2e/build.sh
fi
npx tsc -p e2e/tsconfig.json
node --no-warnings --test --test-concurrency=1 e2e/*.test.ts
