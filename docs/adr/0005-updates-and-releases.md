# Releases are built on the owner's Mac, and the app updates itself from GitHub

A release is built, signed and checked on the owner's Mac with `make release`, uploaded to
GitHub as a draft, and published with `make publish` once CI passed for its tag. GitHub
Actions only runs the checks. The app updates itself with Tauri's updater plugin from the
`latest.json` of the newest GitHub release, Apple silicon only. A package is installed only if
it is signed with the project's updater key and is newer than the running app, and only when
the person chooses Restart to Update.

## Rules

- **Signed packages only.** Every updater package is signed with the updater key; the public
  key is in `tauri.conf.json`. The plugin checks the downloaded bytes before it installs them,
  and `requireSignedVersion` makes it check that the signature was made for the version that
  `latest.json` announces, so an edited `latest.json` cannot pair a new number with an old
  package.
- **Never a downgrade**, and not the same version again: only a higher version is offered.
- **The person decides when.** The app checks shortly after it starts and then once a day,
  while the setting is on (it is on at first); Check Now works when it is off. A new version
  downloads in the background. Nothing is installed or restarted until the person chooses
  Restart to Update, which shows the version and its notes first, as plain text.
- **Install first, then stop.** Restart to Update installs the package first. Only if that
  worked does the app stop every Connection, put the earlier Automatic Proxy back, end the
  watchdog helper and the PAC server, release the single-instance lock and start the new
  version. If the install fails, the app keeps running with its Connections and says why.
  Connections that were on come back on in the new version, as at every start.
- **Quiet failures.** Offline, a timeout, no release yet, a damaged `latest.json` or a wrong
  signature never crash the app, never notify and never interrupt. Settings shows the last
  result in plain words. A check that could not reach GitHub is tried again after an hour;
  anything else waits for the next day.
- **Straight to the internet.** The updater does not use the system proxy or proxy variables,
  so its requests never go through a Connection, with or without the Automatic Proxy.
- **Only where it can replace itself.** A translocated copy, a copy on a disk image or another
  read-only disk, or one in a folder this Mac user cannot change does not update. The window
  asks the person to move the app to the Applications folder. The app never moves itself.
- **Development builds stay quiet.** A debug build checks only where `MZTC_UPDATE_ENDPOINT`
  points, so it never contacts GitHub by itself; a release build ignores that variable.

## How

- **The version** is written once, in `src-tauri/Cargo.toml` (and its lock file); Tauri reads
  it from there. `make release` sets it.
- **Signing.** No Apple Developer ID yet: the bundle has an ad-hoc signature
  (`signingIdentity: "-"`). Tauri signs the main binary and the bundle, not resources, so the
  bundled `cloudflared` keeps Cloudflare's signature and its pinned checksum
  ([ADR 0001](0001-supervise-official-cloudflared.md)), and `codesign --verify --deep --strict`
  passes. Adding a Developer ID later means a `signingIdentity` and the notarization variables
  Tauri reads; the release steps stay the same.
- **The updater key** is `.keys/updater.key`, not committed; its password is in the login
  Keychain (`multi-zt-client-updater`). `make release` hands both to `tauri build` in the
  environment only.
- **Assets** have no spaces in their names, because GitHub turns spaces into dots:
  `Multi-ZT-Client_<version>_aarch64.dmg`, `….app.tar.gz`, `….app.tar.gz.sig` and
  `latest.json`. `latest.json` names only `darwin-aarch64`.
- **The disk image** is made without driving the Finder (`CI=true`), so no GUI session or
  automation permission is needed. It holds the app and a link to Applications.
- **Restart** starts the new binary directly, not through LaunchServices, so it keeps the
  environment of the running app.
- **Limits.** The check may take 30 seconds and the download 10 minutes and 200 MB.

## Considered Options

- **Build and sign releases in GitHub Actions.** Rejected for now: the updater key would have
  to live in GitHub's secrets, and a compromised workflow could sign anything.
- **Install the update right after the download, or on quit.** Rejected: it would stop the
  person's Connections at a moment they did not choose.
- **Notarize with a Developer ID now.** Not yet available; the ad-hoc signature is the step
  before it.
- **A custom update server.** Rejected: GitHub releases already serve the files, and
  `latest.json` is all the plugin needs.

## Consequences

- macOS has not checked the app. The first open needs **Open Anyway** in System Settings.
- Losing the updater key, or its password, means no installed copy can be updated any more:
  people would have to download a new version by hand. A leaked key lets whoever has it sign
  updates that installed copies accept, until a version with a new public key is installed.
- Translocated copies and copies on the disk image do not update until they are moved.
