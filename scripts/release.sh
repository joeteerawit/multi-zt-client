#!/bin/sh
# make release VERSION=x.y.z [DRY_RUN=1]
#
# Builds, signs and checks a release on this Mac, then commits the version, tags it, pushes
# main and the tag to origin, and uploads a GitHub draft release. `make publish` publishes it.
# The steps and what to do after a failure are in docs/development.md.
#
# Everything that can refuse is checked before anything changes. A failure before the push
# leaves no commit and no tag: the version files are put back. The updater key's password
# goes from the Keychain to the build in the environment only, never in an argument or the
# output. DRY_RUN=1 does every check and the build, then puts the version back and stops:
# no commit, tag, push or GitHub change.
set -eu

. "$(dirname "$0")/release-lib.sh"

version=${VERSION:-}
dry_run=${DRY_RUN:-}
[ -n "$version" ] || fail "say which version: make release VERSION=x.y.z"
check_version_format "$version"
tag="v$version"
cd "$root"

for tool in git npm cargo codesign hdiutil plutil security shasum tar; do need "$tool"; done

# Refusals. Nothing has changed yet.

branch=$(git branch --show-current)
[ "$branch" = main ] || fail "releases come from main, and this is ${branch:-a detached HEAD}"
[ -z "$(git status --porcelain)" ] ||
  fail "the working tree has changes; commit or stash them first (git status)"

git fetch --quiet --tags origin main || fail "cannot fetch from origin"
behind=$(git rev-list --count main..origin/main)
[ "$behind" = 0 ] || fail "main is $behind commit(s) behind origin/main; pull first"

current=$(cargo_version)
last=$(git tag --list 'v[0-9]*' --sort=-v:refname | head -n 1)
if [ -n "$last" ]; then
  version_above "$version" "${last#v}" || fail "$version is not higher than the last release, $last"
else
  version_above "$version" "$current" or-equal ||
    fail "$version is lower than the version in Cargo.toml, $current"
fi

git rev-parse --quiet --verify "refs/tags/$tag" >/dev/null && fail "the tag $tag exists here"
[ -z "$(git ls-remote --tags origin "refs/tags/$tag")" ] || fail "the tag $tag exists on origin"

gh_signed_in
github_main=$(gh api "repos/$REPO/commits/main" --jq .sha) ||
  fail "cannot read main of $REPO on GitHub"
git merge-base --is-ancestor "$github_main" main 2>/dev/null ||
  fail "main on GitHub has commits that main here lacks; pull them first"
github_tags=$(gh api "repos/$REPO/git/matching-refs/tags/$tag" --jq '.[].ref') ||
  fail "cannot read the tags of $REPO"
! printf '%s\n' "$github_tags" | grep -qx "refs/tags/$tag" || fail "the tag $tag exists on GitHub"
releases=$(github_releases)
! printf '%s\n' "$releases" | grep -qx "$tag" || fail "a release $tag exists on GitHub"

notes=$(changelog_notes "$version")
printf '%s' "$notes" | grep -q '[^[:space:]]' ||
  fail "CHANGELOG.md has no notes under '## $version'"

[ -f "$key" ] || fail "the updater key is missing: $key (see docs/development.md)"
security find-generic-password -s "$KEYCHAIN_ITEM" >/dev/null 2>&1 ||
  fail "the Keychain item $KEYCHAIN_ITEM with the key's password is missing"

# From here on a failure puts back what was done, up to the push.

cargo_toml=src-tauri/Cargo.toml
cargo_lock=src-tauri/Cargo.lock
stage=checked
finish() {
  status=$?
  trap - EXIT
  if [ "$status" = 0 ] && [ -z "$dry_run" ]; then
    exit 0
  fi
  case $stage in
    checked) ;;
    version)
      git checkout --quiet -- "$cargo_toml" "$cargo_lock"
      say "The version files are back as they were."
      ;;
    committed | tagged)
      [ "$stage" = tagged ] && git tag --delete "$tag" >/dev/null
      git reset --quiet --soft HEAD~1
      git restore --quiet --staged --worktree -- "$cargo_toml" "$cargo_lock"
      say "The version commit and the tag are undone; nothing was pushed."
      ;;
    tagged-only)
      git tag --delete "$tag" >/dev/null
      say "The tag is deleted; nothing was pushed."
      ;;
    pushing | pushed)
      say "" "The push started, so nothing is undone. To run make release again:" \
        "  gh release delete $tag --repo $REPO --yes   # if a draft was created" \
        "  git push origin :refs/tags/$tag             # if the tag reached origin" \
        "  git tag --delete $tag" \
        "  make release VERSION=$version" \
        "The version commit, if there was one, stays on main and is not made again." >&2
      ;;
  esac
  [ "$status" = 0 ] || say "release $version failed" >&2
  exit "$status"
}
trap finish EXIT
trap 'exit 130' INT TERM

if [ "$version" != "$current" ]; then
  stage=version
  say "Setting the version to $version"
  sed -i '' "1,/^version = /s/^version = \".*\"$/version = \"$version\"/" "$cargo_toml"
  cargo update --quiet --offline --workspace --manifest-path "$cargo_toml"
  [ "$(cargo_version)" = "$version" ] || fail "the version in $cargo_toml did not change"
fi

say "Running the checks CI runs"
sh scripts/check.sh

say "Building and signing the app, the disk image and the updater package"
password=$(security find-generic-password -s "$KEYCHAIN_ITEM" -w) ||
  fail "cannot read the password from the Keychain item $KEYCHAIN_ITEM"
# CI=true: the disk image is made without driving the Finder, so no GUI session is needed.
TAURI_SIGNING_PRIVATE_KEY="$key" TAURI_SIGNING_PRIVATE_KEY_PASSWORD="$password" CI=true \
  npm run tauri build -- --bundles app,dmg --config '{"bundle":{"createUpdaterArtifacts":true}}'
password=

bundle="$target_dir/release/bundle"
app="$bundle/macos/Multi ZT Client.app"
package="$bundle/macos/Multi ZT Client.app.tar.gz"
dmg="$bundle/dmg/Multi ZT Client_${version}_aarch64.dmg"

say "Checking what was built"
codesign --verify --deep --strict "$app" || fail "the app's signature does not verify"
plist_version=$(plutil -extract CFBundleShortVersionString raw -o - "$app/Contents/Info.plist")
[ "$plist_version" = "$version" ] || fail "the app says version $plist_version, not $version"
pinned=$(sed -n 's/^CLOUDFLARED_SHA256=//p' src-tauri/cloudflared.env)
[ "$(shasum -a 256 "$app/Contents/Resources/cloudflared" | cut -d' ' -f1)" = "$pinned" ] ||
  fail "the bundled cloudflared is not the pinned build"
packed_version=$(tar -xzOf "$package" "Multi ZT Client.app/Contents/Info.plist" |
  plutil -extract CFBundleShortVersionString raw -o - -)
[ "$packed_version" = "$version" ] || fail "the updater package holds version $packed_version"
verify_package "$package" "$package.sig" "$version" ||
  fail "the updater package's signature does not match the public key in tauri.conf.json"
hdiutil verify -quiet "$dmg" || fail "the disk image does not verify"
mount=$(mktemp -d)
hdiutil attach -quiet -readonly -nobrowse -mountpoint "$mount" "$dmg" ||
  fail "the disk image does not open"
dmg_ok=yes
[ -L "$mount/Applications" ] || dmg_ok="it has no Applications link"
[ "$(plutil -extract CFBundleShortVersionString raw -o - \
  "$mount/Multi ZT Client.app/Contents/Info.plist" 2>/dev/null)" = "$version" ] ||
  dmg_ok="its app is not version $version"
codesign --verify --deep --strict "$mount/Multi ZT Client.app" 2>/dev/null ||
  dmg_ok="its app's signature does not verify"
hdiutil detach -quiet "$mount" || true
rmdir "$mount" 2>/dev/null || true
[ "$dmg_ok" = yes ] || fail "the disk image is wrong: $dmg_ok"

assets="$target_dir/release/upload/$tag"
base=$(asset_base "$version")
rm -rf "$assets"
mkdir -p "$assets"
cp "$dmg" "$assets/$base.dmg"
cp "$package" "$assets/$base.app.tar.gz"
cp "$package.sig" "$assets/$base.app.tar.gz.sig"

latest="$assets/latest.json"
signature=$(cat "$package.sig")
url=$(package_url "$version")
plutil -create xml1 "$latest"
plutil -insert version -string "$version" "$latest"
plutil -insert notes -string "$notes" "$latest"
plutil -insert pub_date -string "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$latest"
plutil -insert platforms -dictionary "$latest"
plutil -insert platforms.darwin-aarch64 -dictionary "$latest"
plutil -insert platforms.darwin-aarch64.signature -string "$signature" "$latest"
plutil -insert platforms.darwin-aarch64.url -string "$url" "$latest"
plutil -convert json -r "$latest"
[ "$(plutil -extract version raw -o - "$latest")" = "$version" ] &&
  [ "$(plutil -extract platforms.darwin-aarch64.url raw -o - "$latest")" = "$url" ] &&
  [ "$(plutil -extract platforms.darwin-aarch64.signature raw -o - "$latest")" = "$signature" ] ||
  fail "latest.json did not come out right"

release_notes="$target_dir/release/upload/$tag-notes.md"
{
  printf '%s\n\n' "$notes"
  printf 'Download `%s.dmg`, open it and drag Multi ZT Client to Applications. ' "$base"
  printf 'The README says how to open it the first time.\n\n'
  printf 'SHA-256 of the disk image, to compare with `shasum -a 256 %s.dmg`:\n\n' "$base"
  printf '    %s\n' "$(shasum -a 256 "$assets/$base.dmg" | cut -d' ' -f1)"
} >"$release_notes"

say "Built and checked:" "$(cd "$assets" && ls -1)"

if [ -n "$dry_run" ]; then
  say "Dry run: no commit, tag, push or GitHub change. The files are in $assets"
  exit 0
fi

if ! git diff --quiet -- "$cargo_toml" "$cargo_lock"; then
  git add -- "$cargo_toml" "$cargo_lock"
  git commit --quiet -m "chore: release $version"
  stage=committed
  git tag --annotate "$tag" -m "Multi ZT Client $version"
  stage=tagged
else
  git tag --annotate "$tag" -m "Multi ZT Client $version"
  stage=tagged-only
fi

say "Pushing main and $tag to origin"
stage=pushing
git push --atomic origin main "refs/tags/$tag"
stage=pushed

say "Creating the draft release on GitHub"
gh release create "$tag" --repo "$REPO" --draft --verify-tag \
  --title "Multi ZT Client $version" --notes-file "$release_notes" \
  "$assets/$base.dmg" "$assets/$base.app.tar.gz" "$assets/$base.app.tar.gz.sig" "$latest"
uploaded=$(gh api "repos/$REPO/releases" --paginate \
  --jq ".[] | select(.tag_name == \"$tag\") | .assets[].name" | LC_ALL=C sort)
[ "$uploaded" = "$(expected_assets "$version")" ] ||
  fail "the draft has these files instead of the four expected: $uploaded"

say "The draft $tag is on GitHub. When CI has passed for it: make publish VERSION=$version"
