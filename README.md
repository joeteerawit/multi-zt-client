# Multi ZT Client

**Stay connected to several Cloudflare Zero Trust organizations at the same time, from one Mac.**

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/overview-dark.png">
  <img alt="Overview window: three organizations, two of them connected at the same time" src="docs/images/overview-light.png" width="780">
</picture>

> **Status: early, macOS only.** Download it from [Releases](https://github.com/joeteerawit/multi-zt-client/releases), see [Install](#install), or [run it from source](#run-from-source).

## Why this exists

If you work for more than one organization, as a consultant, a contractor, a managed service provider or an
engineer with two employers, each one has its own Zero Trust organization, its own login and its own private network.

The official Cloudflare One Client can switch between organizations, but it is connected to one at a time. So a normal day looks like this:

- You compare a dashboard at Acme with a database at Globex. Switch. Wait. Switch back.
- The connection you left open in the other organization drops when you switch.
- Both companies use `10.0.0.0/16`, so a classic "connect both VPNs" setup cannot tell them apart.
- Adding another organization to the switch menu is up to whoever manages your device.

The command line has a way around this, `cloudflared access tcp`, but then you keep one terminal per network, remember
which port is which, and sign in again whenever a session runs out.

Multi ZT Client puts that into one window: one switch per network, all of them on at once if you like.

## How it works

Each **Connection** is one way into an organization, for example *Nonprod* or *Prod*. For each one the app runs the
official `cloudflared` in the background and gives you a local port that leads into that private network.

```mermaid
flowchart LR
  subgraph Mac["Your Mac"]
    T["Browser, kubectl, curl"]
    A["127.0.0.1:41001"]
    B["127.0.0.1:41002"]
  end
  T --> A & B
  A --> CA["Cloudflare Access<br/>Acme login"] --> NA["Acme private network<br/>10.0.0.0/16"]
  B --> CB["Cloudflare Access<br/>Globex login"] --> NB["Globex private network<br/>10.0.0.0/16"]
  T -. everything else .-> I["Internet"]
```

- **No network takeover.** No virtual interface, no routes. With your yes, the app sets the Mac's Automatic Proxy while a Connection is on, so browsers send only your organizations' names through it, and puts the earlier setting back afterwards. Everything else goes straight to the internet.
- **Same IP ranges are fine.** Every Connection has its own port, so two `10.0.0.0/16` networks never meet.
- **Separate logins.** Each organization has its own session and its own token directory. One cannot use the other's.
- **The organization stays in charge.** Who may connect is decided by its Cloudflare Access policy, and what they may reach by an allow list on its side.
- **No custom protocol.** The app supervises the official `cloudflared` binary, pinned to one version and checked before every start.

## Install

Needs a Mac with Apple silicon and macOS 15 or later.

1. Download `Multi-ZT-Client_<version>_aarch64.dmg` from the
   [latest release](https://github.com/joeteerawit/multi-zt-client/releases/latest).
2. Open it and drag **Multi ZT Client** onto **Applications**. Run it from there: from the disk
   image or the Downloads folder it cannot update itself, and it says so.
3. Open it from Applications. The first time, macOS says **“Multi ZT Client” Not Opened**.
   Click **Done**, not the blue **Move to Trash**, which removes the app. If that happened, drag
   it from the disk image again.
4. Open **System Settings > Privacy & Security**, scroll down to **Security**, and next to
   *“Multi ZT Client” was blocked to protect your Mac* click **Open Anyway**. Confirm with your
   password or Touch ID, then click **Open Anyway** once more. The button is there for about an
   hour after you tried to open the app.

**Apple has not checked this app.** It is not signed with an Apple Developer ID and not
notarized, so macOS cannot tell who made it or whether it was changed after it was published;
that is what the warning means. It does not mean that Apple found a problem. Open it only if
you trust this project and downloaded it from its own release page. The source is here, and
you can [build it yourself](#run-from-source).

**To check a download,** compare its SHA-256 with the one in the release notes (GitHub also
shows it next to the file):

```sh
shasum -a 256 ~/Downloads/Multi-ZT-Client_<version>_aarch64.dmg
```

**Updates.** Once a day, and shortly after it starts, the app asks GitHub whether there is a
newer version. A new version downloads in the background, and the app installs it only if it is
signed with this project's key and newer than the one you have. It never restarts by itself:
**Restart to Update** appears in the Overview, the menu bar and Settings, and shows what is new
first. Your connections turn off for a moment and come back on. To stop the daily check, turn
off **Settings > Updates > Check automatically**; **Check Now** still works.

**What the app contacts.** Besides the organizations you add (through `cloudflared`), only
GitHub: `github.com` and the server GitHub sends release files from, for the update check and the
download. These requests go straight to the internet, never through your connections. Nothing
else is sent anywhere.

**Uninstall.** Turn off **Settings > Open at login** if it is on, choose **Quit and Disconnect
All** in the menu bar, move the app to the Trash, and delete
`~/Library/Application Support/io.github.joeteerawit.multi-zt-client` and
`~/Library/Logs/io.github.joeteerawit.multi-zt-client`.

## Tutorial

This example connects one organization, *Acme*. Repeat it for the next one. All names are made up.

### 1. Prepare the organization (administrator, once)

You need a domain on Cloudflare and a machine inside the private network that can run `cloudflared`.

**a. Create the Access application first**, so the hostname is never open. In the Cloudflare dashboard add a
self-hosted application for `connect-nonprod.acme.example`, with a policy that allows only the people who need it.

**b. Create the tunnel** on the machine inside the network:

```sh
cloudflared tunnel login
cloudflared tunnel create connect-nonprod
```

**c. Say what may be reached.** In `~/.cloudflared/config.yml`:

```yaml
tunnel: <TUNNEL-UUID>
credentials-file: /home/you/.cloudflared/<TUNNEL-UUID>.json

ingress:
  - hostname: connect-nonprod.acme.example
    service: socks-proxy
    originRequest:
      ipRules:                    # anything not listed is refused
        - prefix: 10.0.10.0/24    # web apps
          ports: [80, 443]
          allow: true
        - prefix: 10.0.20.5/32    # a database
          ports: [5432]
          allow: true
  - service: http_status:404
```

> **Do not leave out `ipRules`.** Without them, everyone who passes the Access policy can reach everything that machine can reach.

**d. Check it, then publish it:**

```sh
cloudflared tunnel ingress validate
cloudflared tunnel route dns connect-nonprod connect-nonprod.acme.example
cloudflared tunnel run connect-nonprod
```

Opening `https://connect-nonprod.acme.example` in a private browser window must show the Access login. If it shows anything else, stop and fix the Access application.

### 2. Add the organization in the app

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/add-dark.png">
  <img alt="Add Organization sheet with name, connection, hostname, local port and addresses" src="docs/images/add-light.png" width="780">
</picture>

1. Click **+**.
2. Type a name, then the hostname your administrator gave you. The app suggests a free local port.
3. Under **Addresses**, list the names that belong to this network, for example `*.internal.acme.example`.
   The most specific one wins, and `*.internal.acme.example` does not cover `internal.acme.example` itself.
4. Click **Add and Sign In**. Your browser opens the organization's own login page. Sign in and click **Approve**.

Administrators can hand out a [Profile file](docs/profile-format.md) instead. It fills in the form and never contains a secret.
Import a newer file the same way to update an organization you already have; you stay signed in.

### 3. Turn it on and use it

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/organization-dark.png">
  <img alt="Organization page listing its connections and services" src="docs/images/organization-light.png" width="780">
</picture>

The switch turns a Connection on. The first time, the app asks whether it may set the Mac's Automatic
Proxy. Say yes, and then:

- **Browsers** (Safari, Chrome, and Firefox with its default "Use system proxy settings") open
  `https://grafana.internal.acme.example` through the right Connection by its name. Nothing to type.
- **Services** are listed under their Connection. Add one with **+** in the Connection's heading:
  - a **web app**: **Open** shows it in your browser while the Connection is on. Its host goes through
    the Connection without adding it to Addresses. Give it a **Group**, such as Infra, App or API, to
    list it under that heading.
  - a **database**: the app gives it a local port. **Copy** gives `127.0.0.1:15432`; point any client
    at it, for example `psql -h 127.0.0.1 -p 15432 -U you orders`. The user name and password stay
    in your client.
  - a **Kubernetes cluster**: **Copy** gives a command that adds the proxy to the clusters in your
    kubeconfig with that server. Paste it in Terminal. It runs
    `kubectl config set-cluster <name> --proxy-url=socks5://127.0.0.1:41001` and changes nothing if no
    cluster has that server.

Programs that ignore the Automatic Proxy, such as `curl`, use the Connection's local port, `41001` here:

```sh
curl --socks5-hostname 127.0.0.1:41001 http://wiki.internal.acme.example
```

Now add *Globex* the same way and leave both on.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/menu-dark.png">
  <img alt="Menu bar popover with one switch per connection" src="docs/images/menu-light.png" width="330">
</picture>

Closing the window keeps the Connections on. The menu bar has the same switches.

## What works today

| | |
| --- | --- |
| Several organizations connected at once | Works |
| Sign in with the browser, silent renewal, notice when a session ends | Works |
| Menu bar, light and dark | Works |
| Browser picks the right Connection by name | Works |
| Local ports for databases such as PostgreSQL | Works |
| Open and Copy for Services | Works |
| Download from GitHub and automatic updates | Works |
| Pinned Services | Planned |
| Signed with an Apple Developer ID and notarized | Planned |

## Good to know

- TCP only. No UDP and no ping.
- A name of a Connection that is off does not go over the internet instead: the request fails.
- For an address that starts with `http://`, a browser may first say that the site has no secure
  connection. That is about the site, not the app: choose **Continue to site** if you trust it.
- The app leaves the Automatic Proxy alone if the Mac already has another proxy, and says so. A Mac
  user who may not change network settings gets no browser support; the Connections still work.
- The earlier Automatic Proxy comes back when the last Connection turns off and when the app quits,
  even if it is killed. If it ever stays behind, `networksetup -setautoproxystate "Wi-Fi" off` turns
  it off (use your network service's name, from `networksetup -listallnetworkservices`).
- Access policies that check the device through the Cloudflare One Client will not pass. If your organization requires that client, keep using it.
- Cloudflare notes that long-lived connections through `cloudflared` may close unexpectedly. The app reconnects, but a program using the connection may have to retry.
- Ask before you use this with an organization that is not yours. The tunnel side needs their administrator anyway.

## Run from source

Needs an Apple Silicon Mac with macOS 15 or later, Node.js, Rust and the Xcode command line tools
([Tauri prerequisites](https://tauri.app/start/prerequisites/)).

```sh
git clone https://github.com/joeteerawit/multi-zt-client.git
cd multi-zt-client
npm ci
npm run tauri dev
```

The first run downloads the official `cloudflared` release and checks its checksum.
`npm run tauri build` makes `Multi ZT Client.app`. Checks, folders, a way to try it with separate
data, and how releases are made are in [docs/development.md](docs/development.md).

## Built with

[Tauri 2](https://tauri.app) and React. The [glossary](GLOSSARY.md) explains the words, [docs/adr](docs/adr) the
decisions and [docs/design.md](docs/design.md) the screens. Issues and ideas are welcome.

Released under the [MIT License](LICENSE). The bundled `cloudflared` is Cloudflare's, under the Apache License 2.0.

This is an independent project. It is not made, sponsored or endorsed by Cloudflare. Cloudflare is a trademark of Cloudflare, Inc.
