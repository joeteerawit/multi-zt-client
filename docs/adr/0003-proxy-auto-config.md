# Route with the macOS Automatic Proxy

While at least one Connection is on, the app sets the macOS Automatic Proxy to its own proxy
auto-config (PAC) file, and it puts the previous setting back when the last Connection turns off
or the app quits. This way browsers and other apps that follow the system proxy pick the right
Connection for each name without any per-app setup, and everything else goes straight to the
internet. Every internal service is private and reached only through the app.

## Rules

- **Ask first.** The first time a Connection is on, the window explains and asks. Until the
  person answers, nothing is changed. Saying no leaves the Connections working; Settings has a
  switch to change the answer.
- **Do not overwrite another proxy.** If any enabled network service has a proxy the app did
  not set (an Automatic Proxy, proxy auto-discovery, or a manual web, secure web or SOCKS proxy),
  the app warns and changes nothing.
- **Every enabled network service.** The app sets it on all of them, so moving from Wi-Fi to
  Ethernet keeps working.
- **The most specific pattern wins.** A full name beats a wildcard, and a longer wildcard beats a
  shorter one, so `grafana-prod.internal.acme.example` in Prod wins over `*.internal.acme.example`
  in Nonprod.
- **A Service's host is a full name.** The host of a web app or a Kubernetes cluster goes through
  its Connection without being repeated in Addresses, and it beats another Connection's wildcard.
- **One name, one Connection.** The same Address Pattern or Service host in two Connections
  cannot be saved, because the route would depend on order.
- **A Connection's own hostname is always direct.** The browser signs in there before the
  Connection works, so a wildcard such as `*.acme.example` must not send it into the tunnel.
- **No direct fallback for internal names.** A name that matches goes only through its
  Connection, whether that Connection is on or not. If it is off or down, the request fails
  instead of leaving over the internet.
- **The person's change wins.** If the setting is no longer the app's when it would restore it,
  the app leaves it alone.

## How

- **Matching.** Names are compared in lower case, with one trailing dot dropped and IPv6
  brackets removed. `*.a.example` matches any name that ends in `.a.example`, at any depth, on a
  label boundary: `x.a.example` and `y.x.a.example`, not `xa.example`, and not `a.example` itself
  (list that as its own pattern). Everything else is `DIRECT`.
- **The answer for a match** is `SOCKS5 127.0.0.1:<port>; SOCKS 127.0.0.1:<port>`: browsers that
  know SOCKS5 use the first, Safari the second. Nothing follows them, in particular no `DIRECT`.
- **A pure function** (`src-tauri/src/automatic_proxy/pac.rs`) turns the saved Organizations
  into the file. Only names that pass the checks go in, each written as a JSON string, so a
  hostile Profile or saved file cannot add code. The file uses no PAC helper functions; the tests
  run it in JavaScriptCore, the engine macOS uses for PAC files.
- **Served by the app** on `http://127.0.0.1:<port>/proxy.pac`: loopback only, `GET` only, that
  one path only, a `Host` header that names the server itself (against DNS rebinding), at most
  8 KiB and 3 seconds per request, a few requests at a time, `Cache-Control: no-store`. The port
  is kept between starts if it is free.
- **Cached PAC files.** macOS and browsers keep a PAC file by its URL. The URL the app sets
  carries a version, `?v=<first 12 hex digits of the file's SHA-256>`, so every edit of a
  Connection or Service gives a new URL, which the app sets again; that makes macOS and browsers
  load it. The version is not checked, so an older URL still gets the current file. Switching a
  Connection on or off does not change the file.
- **`networksetup`** is the one way the app reads and changes the setting, behind a small seam so
  tests run a fake. It runs with an empty environment, stdin closed, in its own process group,
  and is killed after 10 seconds, because it can wait for a password. Every change is read back,
  because it sometimes reports an error and exits 0. A failure is shown once; the app tries again
  only when the person turns a Connection on or changes the switch.
- **The earlier setting** of each enabled service is written to `previous-proxy.json` in the
  app's data directory (mode `0600`, written atomically) before the first change, and deleted
  after a full restore. An earlier URL comes back exactly, on or off. A URL that was never set
  cannot become `(null)` again (`networksetup` refuses an empty URL), so it is turned off. If
  only some services are restored, the window names the others and the file keeps them for the
  next try. A failure while setting puts back what was already set.
- **Every exit path.** The app restores when the last Connection turns off, when the switch is
  turned off, and on quit. The watchdog helper ([ADR 0001](0001-supervise-official-cloudflared.md))
  learns the file's path and the `networksetup` path from the app, and restores from the file when
  the app is gone in any other way, `kill -9` included. After a normal quit the file is gone, so
  the helper has nothing to do. The next start repairs anything left behind before it changes
  anything. A lock file next to it keeps the helper and a new start from working on it at the
  same time.
- **Saved files from before.** A file saved by an earlier version, or edited by hand, may hold
  clashes. It is kept: the first claim in saved order wins, Address Patterns before Service
  hosts, and the Service that lost shows why and does nothing until it is fixed.

## Considered Options

- **A system extension or a network filter.** Rejected: it needs the person's approval in System
  Settings, a signed extension and admin rights, for what a PAC file does.
- **Ask the person to set the PAC URL in each browser.** Rejected: every browser and profile
  needs it, and it stays behind when the app is gone.
- **A PAC file served from disk (`file://`).** Rejected: macOS and browsers do not all read
  `file://` PAC files, and the file would stay behind.

## Consequences

- Clients that ignore the system proxy (for example `psql`, `curl` and `kubectl`) need a
  database Service with a local port, `--socks5-hostname`, or a `proxy-url` in the kubeconfig.
- A Mac with another proxy, or a person who may not change network settings, gets no browser
  support; the Connections still work.
- By hand, `networksetup -setautoproxystate "<service>" off` turns the Automatic Proxy off.
