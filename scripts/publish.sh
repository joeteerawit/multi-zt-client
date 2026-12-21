#!/bin/sh
# make publish VERSION=x.y.z [DRY_RUN=1]
#
# Publishes the draft that `make release` uploaded as the latest release, which is what the
# app's update check reads. Refuses unless the draft has its four files, CI passed for the
# tagged commit, and the draft's latest.json announces this version with the right URL and a
# signature that matches the package and the public key in tauri.conf.json. Afterwards it
# checks that the public latest.json gives the new version. DRY_RUN=1 does the checks only.
set -eu

. "$(dirname "$0")/release-lib.sh"

version=${VERSION:-}
dry_run=${DRY_RUN:-}
[ -n "$version" ] || fail "say which version: make publish VERSION=x.y.z"
check_version_format "$version"
tag="v$version"
cd "$root"

for tool in cargo curl plutil; do need "$tool"; done
gh_signed_in

draft=$(gh api "repos/$REPO/releases" --paginate \
  --jq ".[] | select(.tag_name == \"$tag\") | .draft") ||
  fail "cannot list the releases of $REPO"
case $draft in
  true) ;;
  false) fail "$tag is already published" ;;
  *) fail "there is no draft release $tag on GitHub; run make release VERSION=$version first" ;;
esac

files=$(gh api "repos/$REPO/releases" --paginate \
  --jq ".[] | select(.tag_name == \"$tag\") | .assets[] | select(.state == \"uploaded\") | .name" |
  LC_ALL=C sort)
[ "$files" = "$(expected_assets "$version")" ] ||
  fail "the draft $tag should have exactly these files: $(expected_assets "$version" | tr '\n' ' ')"

commit=$(gh api "repos/$REPO/commits/$tag" --jq .sha) || fail "the tag $tag is not on GitHub"
passed=$(gh run list --repo "$REPO" --workflow "$CI_WORKFLOW" --commit "$commit" \
  --json status,conclusion \
  --jq '[.[] | select(.status == "completed" and .conclusion == "success")] | length') ||
  fail "cannot read the CI runs of $REPO"
[ "${passed:-0}" -gt 0 ] ||
  fail "CI has not passed for $commit ($tag) yet: gh run list --repo $REPO --commit $commit"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
base=$(asset_base "$version")
gh release download "$tag" --repo "$REPO" --dir "$work" \
  --pattern latest.json --pattern "$base.app.tar.gz" --pattern "$base.app.tar.gz.sig" ||
  fail "cannot download the draft's files"
latest="$work/latest.json"
[ "$(plutil -extract version raw -o - "$latest" 2>/dev/null)" = "$version" ] ||
  fail "the draft's latest.json does not announce version $version"
[ "$(plutil -extract platforms.darwin-aarch64.url raw -o - "$latest" 2>/dev/null)" = "$(package_url "$version")" ] ||
  fail "the draft's latest.json does not point to $(package_url "$version")"
[ "$(plutil -extract platforms.darwin-aarch64.signature raw -o - "$latest" 2>/dev/null)" = "$(cat "$work/$base.app.tar.gz.sig")" ] ||
  fail "the signature in the draft's latest.json is not the one in $base.app.tar.gz.sig"
verify_package "$work/$base.app.tar.gz" "$work/$base.app.tar.gz.sig" "$version" ||
  fail "the draft's package does not match its signature and the public key in tauri.conf.json"

if [ -n "$dry_run" ]; then
  say "Dry run: $tag is ready to publish. Nothing was changed."
  exit 0
fi

say "Publishing $tag as the latest release"
gh release edit "$tag" --repo "$REPO" --draft=false --latest

public="https://github.com/$REPO/releases/latest/download/latest.json"
tries=0
until [ "$(curl --fail --silent --location --proto '=https' --max-time 20 "$public" |
  plutil -extract version raw -o - - 2>/dev/null)" = "$version" ]; do
  tries=$((tries + 1))
  [ "$tries" -lt 20 ] || fail "$tag is published, but $public does not give $version yet; check it again in a few minutes"
  sleep 6
done
say "$tag is published, and $public gives version $version."
