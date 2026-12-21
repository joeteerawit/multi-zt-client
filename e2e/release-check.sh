#!/bin/sh
# Proves that no test code, port or plugin of the whole-app tests is in a release build:
#
# - without the `e2e` feature, the WebDriver plugin is not in the dependency tree;
# - with it, a release build refuses to compile;
# - the release binary has none of the names the e2e build reads or serves: the WebDriver
#   plugin, its port variable, and the debug-only MZTC_* variables.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root/src-tauri"
: "${CARGO_TARGET_DIR:=$root/src-tauri/target}"
export CARGO_TARGET_DIR

fail() {
  echo "release-check: $*" >&2
  exit 1
}

tree=$(cargo tree --edges normal,build --prefix none)
echo "$tree" | grep -q '^tauri-plugin-wdio-webdriver' && fail "the WebDriver plugin is a dependency without the e2e feature"
cargo tree --edges normal --prefix none --features e2e | grep -q '^tauri-plugin-wdio-webdriver' ||
  fail "this check does not see the plugin even with the feature"
echo "release-check: no WebDriver plugin in the dependency tree without the e2e feature"

if cargo check --release --features e2e --quiet 2> "$CARGO_TARGET_DIR/release-e2e.log"; then
  fail "a release build with the e2e feature compiled"
fi
grep -q "the e2e feature is for debug builds only" "$CARGO_TARGET_DIR/release-e2e.log" ||
  fail "a release build with the e2e feature failed for another reason: $(cat "$CARGO_TARGET_DIR/release-e2e.log")"
echo "release-check: a release build refuses the e2e feature"

# The binary `tauri build` makes, with the frontend in it.
(cd "$root" && npm run build > /dev/null)
cargo build --release --quiet --features tauri/custom-protocol
binary="$CARGO_TARGET_DIR/release/multi-zt-client"
for name in TAURI_WEBDRIVER_PORT wdio-webdriver webdriver MZTC_CLOUDFLARED MZTC_NETWORKSETUP MZTC_UPDATE_ENDPOINT \
  "debug build:"; do
  if strings -a "$binary" | grep -q -i -- "$name"; then
    fail "the release binary contains \"$name\""
  fi
done
echo "release-check: $binary has no WebDriver server and reads no MZTC_* variable"
