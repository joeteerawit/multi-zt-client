#!/bin/sh
# Downloads the pinned cloudflared release, checks it, and puts the binary where the app
# bundles it from (src-tauri/resources/cloudflared, not committed).
#
# The pin is in src-tauri/cloudflared.env. Both the archive and the binary inside it must
# match their checksums; otherwise nothing is written.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
pin="$root/src-tauri/cloudflared.env"
target_dir="$root/src-tauri/resources"
target="$target_dir/cloudflared"

value() {
  sed -n "s/^$1=//p" "$pin"
}
version=$(value CLOUDFLARED_VERSION)
archive_sha256=$(value CLOUDFLARED_ARCHIVE_SHA256)
binary_sha256=$(value CLOUDFLARED_SHA256)

sha256() {
  shasum -a 256 "$1" | cut -d' ' -f1
}

if [ -f "$target" ] && [ "$(sha256 "$target")" = "$binary_sha256" ]; then
  echo "cloudflared $version is already in place"
  exit 0
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

url="https://github.com/cloudflare/cloudflared/releases/download/$version/cloudflared-darwin-arm64.tgz"
echo "Downloading $url"
curl --fail --silent --show-error --location --proto '=https' --tlsv1.2 \
  --output "$work/cloudflared.tgz" "$url"

actual=$(sha256 "$work/cloudflared.tgz")
if [ "$actual" != "$archive_sha256" ]; then
  echo "error: archive checksum is $actual, expected $archive_sha256" >&2
  exit 1
fi

tar -xzf "$work/cloudflared.tgz" -C "$work" cloudflared
actual=$(sha256 "$work/cloudflared")
if [ "$actual" != "$binary_sha256" ]; then
  echo "error: binary checksum is $actual, expected $binary_sha256" >&2
  exit 1
fi

mkdir -p "$target_dir"
chmod 755 "$work/cloudflared"
mv "$work/cloudflared" "$target"
echo "cloudflared $version is in $target"
