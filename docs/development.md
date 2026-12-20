# Development

[Run from source](../README.md#run-from-source) has the first steps.

## Checks

```sh
npm run build
cd src-tauri && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

The Rust tests run the supervisor and the Sessions against a fake cloudflared that writes the real
one's output; no test signs in anywhere or opens a browser.

`npm run tauri build` makes `Multi ZT Client.app` and a `.dmg` in `src-tauri/target/release/bundle/`.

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

## Folders

One folder per domain concept, with the same names in Rust and TypeScript. The words are defined in the
[glossary](../GLOSSARY.md).

```text
src/                     React window
  app/                   shell: entry point, window, theme
  organization/          Organization and its Session
  connection/            Connection and its Address Patterns
  service/               Service
  profile/               Profile
src-tauri/               Tauri app (Rust)
  src/app/               shell: windows, menu bar, commands, storage, log
  src/organization/      Organization, Session, its cloudflared home
  src/connection/        Connection, Address Pattern, cloudflared and its supervisor
  src/service/           Service
  src/profile/           Profile parser and the version 1 sample
  cloudflared.env        the pinned cloudflared release
scripts/
  fetch-cloudflared.sh   downloads and checks the pinned cloudflared
docs/
  design.md              screens, states and UI rules
  design/                mockups
  images/                screenshots for the README (made-up data)
  adr/                   decisions
  profile-format.md      the Profile file
```
