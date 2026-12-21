# Development

[Run from source](../README.md#run-from-source) has the first steps.

## Checks

```sh
npm run build
cd src-tauri && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

The Rust tests run the supervisor and the Sessions against a fake cloudflared that writes the real
one's output; no test signs in anywhere or opens a browser. The Automatic Proxy tests run a fake
`networksetup` (a shell script in a temporary directory) and never the real one; one of them kills
a test app with `kill -9` and checks that the watchdog helper restores the setting. The PAC tests
run the generated file in JavaScriptCore
(`/System/Library/Frameworks/JavaScriptCore.framework/Versions/Current/Helpers/jsc`). The
kubeconfig command tests use your `kubectl`, if there is one, on a kubeconfig in a temporary
directory, and are skipped otherwise.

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

Another `HOME` does not keep the Mac's Automatic Proxy apart: it is one setting for the whole Mac.
The app changes it only after you said yes, and puts it back afterwards. To try the app with no
way to reach `networksetup` at all, start it in a sandbox that may not run it:

```sh
sandbox-exec -p '(version 1) (allow default) (deny process-exec (literal "/usr/sbin/networksetup"))' \
  env HOME=~/mztc-try "src-tauri/target/debug/bundle/macos/Multi ZT Client.app/Contents/MacOS/multi-zt-client"
```

Besides `organizations.json`, the data directory holds `automatic-proxy.json` (the answer and the
PAC server's port) and, while the app's setting is on the Mac, `previous-proxy.json` (the earlier
setting of each network service).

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
src-tauri/               Tauri app (Rust)
  src/app/               shell: windows, menu bar, commands, storage, log
  src/organization/      Organization, Session, its cloudflared home, who claims which name
  src/connection/        Connection, Address Pattern, cloudflared, its supervisor and watchdog
  src/service/           Service, database local ports, the kubectl command for Copy
  src/automatic_proxy/   Automatic Proxy: PAC file and server, networksetup, restore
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
