#!/bin/sh
# Builds what the whole-app tests run, into $CARGO_TARGET_DIR/e2e (or $E2E_BUILD):
#
#   app/Multi ZT Client.app   the debug build under test, with the `e2e` feature
#   update/                   a newer debug build (999.0.0) as an updater package: the .tar.gz,
#                             its .sig, and other.sig, made with another key
#   keys/                     two throwaway updater keys, made here once; never .keys/
#
# Both builds have their own bundle identifier (e2e/tauri.e2e.json) and trust only the
# throwaway key.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
: "${CARGO_TARGET_DIR:=$root/src-tauri/target}"
export CARGO_TARGET_DIR
build=${E2E_BUILD:-$CARGO_TARGET_DIR/e2e}
bundle="$CARGO_TARGET_DIR/debug/bundle/macos"
# No debugger needed: a debug build without debug info is about a third of the size.
export CARGO_PROFILE_DEV_DEBUG=${CARGO_PROFILE_DEV_DEBUG:-0}
# Make no disk image and drive no Finder.
export CI=true

mkdir -p "$build/keys" "$build/app" "$build/update"
password=throwaway
for key in test other; do
  if [ ! -f "$build/keys/$key.key" ]; then
    npx tauri signer generate --ci -p "$password" -w "$build/keys/$key.key" > /dev/null
  fi
done
pubkey=$(cat "$build/keys/test.key.pub")

config() {
  node -e '
    const [base, version, pubkey, artifacts] = process.argv.slice(1);
    const config = JSON.parse(require("fs").readFileSync(base, "utf8"));
    if (version) config.version = version;
    config.plugins = { updater: { pubkey } };
    config.bundle = { createUpdaterArtifacts: artifacts === "yes" };
    process.stdout.write(JSON.stringify(config));
  ' e2e/tauri.e2e.json "$@"
}

echo "e2e: building the newer version, 999.0.0, as an updater package"
TAURI_SIGNING_PRIVATE_KEY="$build/keys/test.key" TAURI_SIGNING_PRIVATE_KEY_PASSWORD="$password" \
  npx tauri build --debug --bundles app --features e2e --config "$(config 999.0.0 "$pubkey" yes)"
rm -rf "$build/update"
mkdir -p "$build/update/other"
cp "$bundle/Multi ZT Client.app.tar.gz" "$bundle/Multi ZT Client.app.tar.gz.sig" "$build/update/"
# The same package signed with a key the app does not trust.
cp "$bundle/Multi ZT Client.app.tar.gz" "$build/update/other/"
npx tauri signer sign -f "$build/keys/other.key" -p "$password" --app-version 999.0.0 \
  "$build/update/other/Multi ZT Client.app.tar.gz" > /dev/null
echo 999.0.0 > "$build/update/version"

echo "e2e: building the version under test"
npx tauri build --debug --bundles app --features e2e --config "$(config "" "$pubkey" no)"
rm -rf "$build/app/Multi ZT Client.app"
cp -Rc "$bundle/Multi ZT Client.app" "$build/app/"
