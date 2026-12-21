# Development

[Run from source](../README.md#run-from-source) has the first steps.

## Checks

```sh
make check
```

It runs `scripts/check.sh`, the same file CI runs: it fetches the pinned cloudflared, then
`npm ci`, `npm run build`, `npm test`, `cargo fmt --check`, `cargo clippy --all-targets -- -D
warnings` and `cargo test`.

`npm test` type-checks and runs the window tests (`src/**/*.test.tsx`, Vitest with jsdom, React
Testing Library and user-event). They render the window and find things by role and label, as a
person does; `src/test/backend.ts` answers the commands with Tauri's IPC mocks
(`@tauri-apps/api/mocks`), records what the window sent and sends `view` events.
`src/app/backend.contract.test.ts` reads `src/app/backend.ts` and the Rust command list and
fails if a command or argument name is in one and not in the other. `npx vitest` runs them while
you edit.

The Rust tests run the supervisor and the Sessions against a fake cloudflared that writes the real
one's output; no test signs in anywhere or opens a browser. The Automatic Proxy tests run a fake
`networksetup` (a shell script in a temporary directory) and never the real one; one of them kills
a test app with `kill -9` and checks that the watchdog helper restores the setting. The PAC tests
run the generated file in JavaScriptCore
(`/System/Library/Frameworks/JavaScriptCore.framework/Versions/Current/Helpers/jsc`). The
kubeconfig command tests use your `kubectl`, if there is one, on a kubeconfig in a temporary
directory, and are skipped otherwise. The update tests run the updater plugin on Tauri's mock
runtime against a local HTTP server, with a package signed by a throwaway key
(`src-tauri/src/update/fixtures/`), and the update schedule against a fake source and a fake wall
clock.

`npm run tauri build` makes `Multi ZT Client.app` and a `.dmg` in `src-tauri/target/release/bundle/`,
both with an ad-hoc signature. Add `CI=true` to make the disk image without driving the Finder,
for example over SSH.

## Whole-app tests

```sh
make e2e                 # builds, then runs e2e/*.test.ts; E2E_SKIP_BUILD=1 reuses the builds
make e2e-release-check   # proves none of it is in a release build
```

`make e2e` (macOS only) builds the app with the `e2e` feature into `$CARGO_TARGET_DIR/e2e`
(`e2e/build.sh`): a debug build with its own bundle identifier (`e2e/tauri.e2e.json`), so it never
meets an installed copy's single-instance lock or data, and a newer build (999.0.0) as an
updater package signed with a throwaway key made there. The tests then start the real app and
use it through its windows, by role and label, with the WebDriver server that
[`tauri-plugin-wdio-webdriver`](https://crates.io/crates/tauri-plugin-wdio-webdriver) embeds
in the `e2e` build; `e2e/lib/webdriver.ts` is a small client for it. Clicks and keys are events
in the page: the mouse does not move, and the app does not take the focus when it starts.

Each test gets a temporary folder with its own `HOME`, a copy of the app, and fakes the debug
build runs instead of the real programs: `MZTC_CLOUDFLARED` (`e2e/fakes/cloudflared.ts`, a
SOCKS5 proxy to local servers that signs in when the app opens its link), `MZTC_NETWORKSETUP`
(`e2e/fakes/networksetup.sh`) and an `open` first on `PATH` that only records the link. A release
build ignores both variables, like `MZTC_UPDATE_ENDPOINT`. The app runs under `sandbox-exec`,
which may not run the real `networksetup`, `open`, `pbcopy`, `osascript` or `security`, may not
write to the installed app's data, `~/Library/LaunchAgents`, `~/Library/Keychains` or
`/Applications`, may not read `.keys/`, and reaches only loopback. A failed test saves a
screenshot of the app's window (the webview only), its text and the logs under
`$CARGO_TARGET_DIR/e2e/artifacts` (or `E2E_ARTIFACTS`).

Not covered: **Import from File…**. It opens the macOS file dialog, which a WebDriver server in the
webview cannot reach. The window tests cover the sheet, and the Rust tests cover reading the file.

`make e2e-release-check` checks that the plugin is not in the dependency tree without the
feature, that a release build with the feature does not compile, and that a release binary has
no WebDriver server and none of the `MZTC_*` names. It makes a full release build.

## Try it without touching your own data

The app keeps its data in `~/Library/Application Support/io.github.joeteerawit.multi-zt-client`
and its log in `~/Library/Logs/io.github.joeteerawit.multi-zt-client`. Start the built binary with
another `HOME` to keep both apart, and quit any other running copy first (only one runs at a time):

```sh
npm run tauri build -- --debug --bundles app
mkdir -p ~/mztc-try
HOME=~/mztc-try "src-tauri/target/debug/bundle/macos/Multi ZT Client.app/Contents/MacOS/multi-zt-client"
```

Run it from a path without symlinks (not `/tmp`): Tauri refuses to start from one.

Another `HOME` does not keep the Mac's Automatic Proxy apart: it is one setting for the whole Mac.
The app changes it only after you said yes, and puts it back afterwards. To try the app with no
way to reach `networksetup` at all, start it in a sandbox that may not run it:

```sh
sandbox-exec -p '(version 1) (allow default) (deny process-exec (literal "/usr/sbin/networksetup"))' \
  env HOME=~/mztc-try "src-tauri/target/debug/bundle/macos/Multi ZT Client.app/Contents/MacOS/multi-zt-client"
```

Besides `organizations.json`, the data directory holds `automatic-proxy.json` (the answer and the
PAC server's port), `updates.json` (the automatic update check, once it was changed) and, while
the app's setting is on the Mac, `previous-proxy.json` (the earlier setting of each network
service).

### Updates in a development build

A debug build never checks GitHub by itself: it checks only where `MZTC_UPDATE_ENDPOINT` points,
and a release build ignores that variable. To try an update, serve a `latest.json` and a package
signed with a throwaway key from your own machine, and build both versions with that key's
public key:

```sh
npm run tauri signer generate -- --ci -p throwaway -w /tmp/mztc-key/test.key
KEY="$(cat /tmp/mztc-key/test.key.pub)"
npm run tauri build -- --debug --bundles app \
  --config "{\"plugins\":{\"updater\":{\"pubkey\":\"$KEY\"}},\"bundle\":{\"createUpdaterArtifacts\":true}}"
```

Signing needs `TAURI_SIGNING_PRIVATE_KEY=/tmp/mztc-key/test.key` and
`TAURI_SIGNING_PRIVATE_KEY_PASSWORD=throwaway` in the environment of the build. Then start the
older version with `MZTC_UPDATE_ENDPOINT=http://127.0.0.1:8123/latest.json` and the same `HOME`
and sandbox as above, from a copy in a folder it can change.

## Releases

Releases are built and signed on the owner's Mac; GitHub Actions only runs the checks
([ADR 0005](adr/0005-updates-and-releases.md)). You need `gh`, signed in to github.com with push
access, the updater key and its password.

1. Write what changed under `## <version>` in `CHANGELOG.md`, for the people who use the app,
   and commit it on `main`.
2. `make release VERSION=0.1.1 DRY_RUN=1` runs every check and the build and changes nothing.
3. `make release VERSION=0.1.1` refuses, before it changes anything, if the version is not
   plain `x.y.z` or not higher than the last tag (the first release may equal the version in
   `Cargo.toml`), if the tree has changes, the branch is not `main`, `main` is behind `origin`
   or GitHub, the tag or the release exists, `CHANGELOG.md` has no notes for the version, the key
   or its Keychain item is missing, or `gh` is not signed in. Then it sets the version in
   `src-tauri/Cargo.toml` and `Cargo.lock` (the one place it lives), runs `make check`, builds
   the app, the disk image and the signed updater package, and checks them: `codesign --verify
   --deep --strict`, the version inside the bundle and the package, the bundled cloudflared's
   checksum, the package's signature against the public key in `tauri.conf.json`, and the disk
   image with its Applications link. It writes `latest.json` with the notes from
   `CHANGELOG.md`, commits the version if it changed, tags `v0.1.1`, pushes `main` and the tag to
   `origin` (GitLab and GitHub) and creates a GitHub **draft** with the four files. They are in
   `src-tauri/target/release/upload/v0.1.1/`.
4. Wait for CI on the tagged commit, then `make publish VERSION=0.1.1` (`DRY_RUN=1` to check
   only). It refuses unless the draft has its four files, CI passed for the tag's commit, and the
   draft's `latest.json` names this version, the right URL and the package's signature. Then it
   publishes the draft as the latest release and checks that
   `https://github.com/joeteerawit/multi-zt-client/releases/latest/download/latest.json` gives
   the new version. Installed copies update within a day.

**After a failure.** Before the push, a failure leaves no commit and no tag: the version files
are put back, so fix the cause and run `make release` again. If the push or the draft failed,
the script prints what to undo: delete the draft if there is one
(`gh release delete v0.1.1 --repo joeteerawit/multi-zt-client --yes`), the tag on origin
(`git push origin :refs/tags/v0.1.1`) and here (`git tag --delete v0.1.1`), then run
`make release` again. The version commit stays on `main` and is not made twice.

### The updater key

Updates are signed with `.keys/updater.key` (minisign, made with `tauri signer generate`). It
is not committed. Its password is in the login Keychain as `multi-zt-client-updater`:

```sh
security add-generic-password -a "$USER" -s multi-zt-client-updater -w
```

asks for it once. `make release` reads it with `security find-generic-password -w` and hands it
to `tauri build` in the environment only, never as an argument or in the output. The public key
is in `src-tauri/tauri.conf.json` (`plugins.updater.pubkey`); every installed copy trusts only
that key.

Keep a backup of the key file and of its password, apart from each other, for example in a
password manager and on an encrypted disk that is not this Mac.

- **If the key or its password is lost,** no installed copy can be updated any more. Make a new
  key, put its public key in `tauri.conf.json` and release a new version; everyone has to
  download that one by hand, once.
- **If the key leaks,** whoever has it can sign packages that installed copies accept, as soon as
  they can also serve them from this repository's latest release. Make a new key and release
  with it at once, tell people to download that version by hand, and revoke GitHub access that
  may have been exposed with it. Copies that installed the new version trust only the new key.

## Folders

One folder per domain concept, with the same names in Rust and TypeScript. The words are defined in the
[glossary](../GLOSSARY.md).

```text
src/                     React window
  app/                   shell: entry point, window, theme
  organization/          Organization and its Session
  connection/            Connection and its Address Patterns
  service/               Service, its row and its sheet
  automaticProxy/        Automatic Proxy question
  profile/               Profile
  update/                Updates: Settings group, Restart to Update sheet
src-tauri/               Tauri app (Rust)
  src/app/               shell: windows, menu bar, commands, storage, log
  src/organization/      Organization, Session, its cloudflared home, who claims which name
  src/connection/        Connection, Address Pattern, cloudflared, its supervisor and watchdog
  src/service/           Service, database local ports, the kubectl command for Copy
  src/automatic_proxy/   Automatic Proxy: PAC file and server, networksetup, restore
  src/profile/           Profile parser and the version 1 sample
  src/update/            Updates: the daily check, the updater plugin, where the app runs
  src/app/programs.rs    the cloudflared and networksetup it runs; fakes in a debug build
  examples/verify_update.rs  checks a package's signature for make release and make publish
  cloudflared.env        the pinned cloudflared release
e2e/                     whole-app tests: build.sh, run.sh, release-check.sh, fakes/, lib/
Makefile                 make check, make e2e, make release, make publish
CHANGELOG.md             what changed, for the people who use the app
scripts/
  fetch-cloudflared.sh   downloads and checks the pinned cloudflared
  check.sh               the checks CI runs
  release.sh, publish.sh make release, make publish
  release-lib.sh         what both share
docs/
  design.md              screens, states and UI rules
  design/                mockups
  images/                screenshots for the README (made-up data)
  adr/                   decisions
  profile-format.md      the Profile file
```
