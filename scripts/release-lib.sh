# Shared by release.sh and publish.sh: names, checks and messages. Sourced, not run.
#
# GitHub commands always name the repository: `origin` pushes to two remotes, so gh must not
# guess it from git.

REPO=joeteerawit/multi-zt-client
KEYCHAIN_ITEM=multi-zt-client-updater
CI_WORKFLOW=ci.yml

root=$(cd "$(dirname "$0")/.." && pwd)
key="$root/.keys/updater.key"
target_dir=${CARGO_TARGET_DIR:-$root/src-tauri/target}

say() {
  printf '%s\n' "$@"
}

fail() {
  printf 'error: %s\n' "$*" >&2
  exit 1
}

need() {
  command -v "$1" >/dev/null 2>&1 || fail "$1 is not installed"
}

# Plain semver: three numbers without leading zeros, nothing else.
check_version_format() {
  printf '%s\n' "$1" | grep -Eq '^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$' ||
    fail "VERSION must be a plain version like 1.2.3, not '$1'"
}

# Succeeds if version $1 is higher than $2, or equal when $3 is "or-equal".
version_above() {
  printf '%s\n%s\n' "$1" "$2" | awk -F. -v allow="${3:-}" '
    NR == 1 { a1 = $1; a2 = $2; a3 = $3 }
    NR == 2 {
      if (a1 != $1) exit !(a1 + 0 > $1 + 0)
      if (a2 != $2) exit !(a2 + 0 > $2 + 0)
      if (a3 != $3) exit !(a3 + 0 > $3 + 0)
      exit !(allow == "or-equal")
    }'
}

# The version in src-tauri/Cargo.toml, the one place it is written.
cargo_version() {
  sed -n 's/^version = "\(.*\)"$/\1/p' "$root/src-tauri/Cargo.toml" | head -n 1
}

# The text under `## <version>` in CHANGELOG.md, without the blank lines around it. Lines
# wrapped in the file are joined, so each paragraph and each `- ` item is one line: the app
# shows the notes as plain text.
changelog_notes() {
  awk -v heading="## $1" '
    $0 == heading { inside = 1; next }
    inside && /^## / { exit }
    inside && /^[[:space:]]*$/ { lines[++n] = ""; next }
    inside && n > 0 && lines[n] != "" && $0 !~ /^- / {
      sub(/^[[:space:]]+/, ""); lines[n] = lines[n] " " $0; next
    }
    inside { lines[++n] = $0 }
    END {
      first = 1; while (first <= n && lines[first] ~ /^[[:space:]]*$/) first++
      last = n; while (last >= first && lines[last] ~ /^[[:space:]]*$/) last--
      for (i = first; i <= last; i++) print lines[i]
    }' "$root/CHANGELOG.md"
}

# Asset names on GitHub: no spaces, which GitHub would turn into dots.
asset_base() {
  printf 'Multi-ZT-Client_%s_aarch64' "$1"
}

package_url() {
  printf 'https://github.com/%s/releases/download/v%s/%s.app.tar.gz' "$REPO" "$1" "$(asset_base "$1")"
}

# Every asset of a release, one name per line, sorted.
expected_assets() {
  base=$(asset_base "$1")
  printf '%s\n' "$base.app.tar.gz" "$base.app.tar.gz.sig" "$base.dmg" latest.json | LC_ALL=C sort
}

# Checks an updater package as the app does: the signature against the public key in
# tauri.conf.json, made for this version.
verify_package() {
  cargo run --quiet --manifest-path "$root/src-tauri/Cargo.toml" --example verify_update -- \
    "$1" "$2" "$3"
}

gh_signed_in() {
  need gh
  gh auth status --hostname github.com >/dev/null 2>&1 ||
    fail "gh is not signed in to github.com; run: gh auth login"
}

# The tag names of every release on GitHub, drafts included.
github_releases() {
  gh api "repos/$REPO/releases" --paginate --jq '.[].tag_name' ||
    fail "cannot list the releases of $REPO"
}
