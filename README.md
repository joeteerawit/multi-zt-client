# multi-zt-client

Desktop client for people who work in several Cloudflare Zero Trust organizations at the same time.

**Status:** early scaffold. The macOS app opens an empty Overview window. It has the domain types and
a [Profile](docs/profile-format.md) parser, but it cannot sign in or connect yet.

## Idea

One `cloudflared access tcp` process per Connection, each on its own loopback port. On the server side, each
Connection is one hostname behind Cloudflare Access whose tunnel ingress is `socks-proxy`, so the local port
is a SOCKS5 proxy into that part of the organization's private network.

```text
Desktop UI (Tauri 2 + React)
 ├─ cloudflared access tcp -> 127.0.0.1:41001 (SOCKS5) -> organization A, Nonprod
 ├─ cloudflared access tcp -> 127.0.0.1:41002 (SOCKS5) -> organization A, Prod
 └─ cloudflared access tcp -> 127.0.0.1:41003 (SOCKS5) -> organization B, Nonprod
```

- Browsers pick the Connection with a PAC file; everything else goes direct.
- Overlapping private CIDRs do not conflict, because each Connection has its own port.
- Destinations are limited at the connector with `ipRules`, which deny by default.

## Limits

- TCP only: no UDP, no ICMP.
- Access policies that require Gateway or WARP device posture will not pass, because the device is not enrolled in WARP.
- Clients without SOCKS support (for example `psql`) need a local port forward on top of the proxy.

## Run

Needs macOS, Node.js, Rust and the Xcode command line tools
([Tauri prerequisites](https://tauri.app/start/prerequisites/)).

```sh
npm install
npm run tauri dev
```

Checks:

```sh
npm run build
cd src-tauri && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

`npm run tauri build` makes `Multi ZT Client.app` and a `.dmg` in `src-tauri/target/release/bundle/`.

## Folders

One folder per domain concept, with the same names in Rust and TypeScript. The words are defined in the
[glossary](GLOSSARY.md).

```text
src/                     React window
  app/                   shell: entry point, window, theme
  organization/          Organization and its Session
  connection/            Connection and its Address Patterns
  service/               Service
  profile/               Profile
src-tauri/               Tauri app (Rust)
  src/organization/      Organization, Session
  src/connection/        Connection, Address Pattern
  src/service/           Service
  src/profile/           Profile parser and the version 1 sample
docs/
  design.md              screens, states and UI rules
  design/                mockups
  adr/                   decisions
  profile-format.md      the Profile file
```

## Docs

- [Glossary](GLOSSARY.md)
- [Design](docs/design.md) and [mockups](docs/design/)
- [Profile format](docs/profile-format.md)
- Decisions:
  [0001 supervise the official cloudflared](docs/adr/0001-supervise-official-cloudflared.md),
  [0002 one Connection per permission boundary](docs/adr/0002-organization-and-connection-model.md),
  [0003 route with the macOS Automatic Proxy](docs/adr/0003-proxy-auto-config.md),
  [0004 sessions](docs/adr/0004-sessions.md)

Not affiliated with Cloudflare.
