# Design

The mockups in [`design/`](design/) are the reference for sizes, colours and layout. Each screen
has a light and a dark version; [`Auto.html`](design/Auto.html) is the Overview that follows the
Mac setting, and its CSS variables are the ones in [`src/app/theme.css`](../src/app/theme.css).
The words on screen follow the [glossary](../GLOSSARY.md).

| Screen | Light | Dark |
| --- | --- | --- |
| Overview | [Main](design/Main.png) | [Main-Dark](design/Main-Dark.png) |
| Overview, follows the Mac | [Auto](design/Auto.png) | same file |
| Organization | [Organization](design/Organization.png) | [Organization-Dark](design/Organization-Dark.png) |
| Add Organization | [Add](design/Add.png) | [Add-Dark](design/Add-Dark.png) |
| Menu bar | [Menu](design/Menu.png) | [Menu-Dark](design/Menu-Dark.png) |
| Settings | no mockup yet | no mockup yet |

Built: everything on this page except what is marked _(not built)_. Not built yet are the
Automatic Proxy ([ADR 0003](adr/0003-proxy-auto-config.md)), local ports for databases, opening
or copying Services, Pinned Services and updates; those controls are not shown, so nothing on
screen does nothing. States marked _(not drawn)_ have no mockup yet; they describe the built
behaviour until one exists.

## Window

A full-height sidebar on the left, a toolbar across the content, and solid content below it. The
window controls sit in the sidebar.

The sidebar lists Overview, then an **Organizations** heading with one row per Organization, then
Settings at the bottom. Each Organization row shows its status on the right in secondary text:
`1 of 2` (Connections on), `On` (all on) or `Signed out`.

## Overview

Toolbar: the title **Overview** with `2 of 4 connections on` below it. Toolbar buttons on the
right: **Restart to Update** (only when an update is ready, _not built_) and **Add organization**
(`+`).

Content: one grouped list per Organization, headed by its name and the signed-in email. Each row is
a Connection: name, a line that is solid accent when on and dashed when off, the number of
Services, and a switch. Below the Organizations, **Pinned Services** _(not built)_ lists Services
with their Organization and Connection, their address, and **Copy** or **Open**. A footnote says
`All other traffic goes straight to the internet.`

A Connection that is neither plainly on nor off shows its state in place of the line
_(not drawn)_: `Connecting…`, `Reconnecting…`, `Failed: <reason>` with **Retry**,
`Port in use: <reason>`, `Needs its own sign-in` with **Sign In…**, and during its sign-in
`Finish signing in in your browser.` with **Cancel**. A failed sign-in is explained under the
Organization's list.

States:

- **No organizations yet** _(built, not drawn)_: sidebar with Overview only, toolbar title only, and a centred
  `No organizations yet` with `Organizations you add appear here.` below it.
- **With organizations**: as in the mockup.
- **Signed-out or ended Organization**: its rows show **Sign In…** instead of a switch, and the
  heading says `Session ended` instead of the email (Globex in the mockup).
- **No pinned Services** _(not drawn)_: the Pinned Services section is not shown.
- **Saved file damaged** _(not drawn)_: a notice under the toolbar says where the file was kept.

## Organization

Toolbar: the Organization name with `Signed in as sam@acme.example` below it. Toolbar buttons:
**Sign Out**, **Edit organization** (pencil) and **Add connection** (`+`).

The subtitle also says when the Session ends: `Signed in as sam@acme.example, until 18:30`.

Content: one grouped list per Connection. The heading shows the Connection name,
`Local proxy 127.0.0.1:41001`, an **Edit** button (pencil, labelled `Edit Nonprod`,
_not drawn_) and the Connection's switch. Each row is a Service: name, kind
(Web app, PostgreSQL, Kubernetes), address in monospace, and **Open** for web apps or **Copy** for
the rest _(not built)_. A database shows `127.0.0.1:<local port>`; a Kubernetes cluster shows the
Connection's `socks5://` proxy. Until database local ports exist, a database shows its own
`host:port`, and its kind is `Database`, because a Profile does not name the engine.

Without an organization token, a footnote says that each Connection signs in on its own.

States:

- **Signed out, signing in, ended** _(not drawn)_: the toolbar shows **Sign In…** instead of **Sign Out**, the
  subtitle says `Signed out`, `Signing in…` or `Session ended`, and Connection headings show no
  switch.
- **Active**: as in the mockup.

## Add Organization

A sheet over the window, 480 wide, with three grouped forms, label on the left and value on the
right:

- **Organization**: Name, with the hint `Shown in this app only.`
- **First Connection**: Name, Hostname, Local port, with the hint
  `Your administrator gives you the hostname. Change the port only if another app uses it.`
- **Addresses**: one Address Pattern per line in a monospace field, with the hint
  `One per line. The most specific address wins. Everything else stays direct.`

Buttons: **Import from File…** on the left (reads a [Profile](profile-format.md)), **Cancel** and
**Add and Sign In** (default, accent) on the right.

The same sheet edits an Organization: only its name, with **Remove Organization…** on the left,
which asks first. A Connection has its own sheet with the First Connection and Addresses groups:
**Add** from the toolbar `+`, and **Save** or **Remove Connection…** from its pencil _(not
drawn)_. A Profile's other Connections and all its Services are kept when it is imported.

Keyboard: Escape cancels, Return is the default button, Tab stays in the sheet, and focus goes
back to where it was.

States:

- **Empty** _(not drawn)_: **Add and Sign In** is disabled until Name, Hostname and Local port are filled in.
- **Imported** _(not drawn)_: the fields are filled from the Profile and stay editable.
- **Invalid** _(not drawn)_: an Address Pattern or port already used by another Connection (the
  message names it), a port another app uses, or a Profile that does not parse is explained under
  its field, and the sheet cannot be saved ([ADR 0003](adr/0003-proxy-auto-config.md)).

## Menu bar

A popover from the menu bar icon (a template image), titled **Multi ZT Client**. It is a
borderless window under the icon with the Popover material behind the CSS glass, and it hides
when it loses focus. One row per Connection: Connection
name, Organization below it in secondary text, and a 54x24 switch. Under a separator:
**Open Multi ZT Client** and **Quit and Disconnect All**.

States:

- **On, off**: the switch.
- **Session ended**: the secondary text says `Globex, sign in again` and the switch is dimmed.
- **Connecting, reconnecting** _(not drawn)_: the switch is on; the secondary text says `Connecting…`
  or `Reconnecting…`.
- **Failed, port in use** _(not drawn)_: the switch is off; the secondary text says `Failed` or `Port in use`.
- **Needs its own sign-in, signed out** _(not drawn)_: as Session ended.

Closing the window keeps the app and its Connections running; the Dock icon and **Open Multi ZT
Client** bring it back. **Quit and Disconnect All** and Cmd-Q stop every Connection and quit.

## Settings

No mockup yet. It uses grouped lists with label left and value right: **General** with
`Open at login` (a switch, off at first), **About** with the app and cloudflared versions, and
**Logs** with **Show Logs**, which opens the log folder. It has no theme option: the app follows
the Mac.

## Connection states

| State | Switch | Shown as |
| --- | --- | --- |
| Off | off | dashed line |
| Connecting | on | `Connecting…` in secondary text |
| On | on | solid accent line |
| Reconnecting | on | `Reconnecting…` in secondary text |
| Failed | off | `Failed` in secondary text |
| Port in use | off | `Port in use` in secondary text |

Only Off and On are in the mockups. The other rows are the rule to follow until they are drawn.

## UI rules

- Glass only for toolbar buttons, the sheet and the menu bar popover. Content is solid.
- The sidebar runs the full height of the window.
- Lists are grouped.
- Forms put the label on the left and the value on the right.
- Blue is only the accent colour.
- A Connection is switched on and off by a switch. A signed-out Organization shows **Sign In…**
  instead.
- Icon-only controls have accessibility labels, for example `Add organization`. Icons next to a text
  label are hidden from assistive technology.
- Glass becomes solid with **Reduce Transparency** or **Increase Contrast**, and Increase Contrast
  adds a 1px outline to glass, switches and push buttons. WebKit has no media query for Reduce
  Transparency, so the app reads the setting and passes it to the window.
- The app follows the Mac light/dark setting live. There is no theme switch in the app.

## Sizes

| Element | Size |
| --- | --- |
| Body text | 13 |
| Secondary text | 11 |
| Toolbar | 52 high, buttons 36 |
| Sidebar | 220 wide, rows 32 |
| List row | 40 |
| Push button | 24 high |
| Switch in lists | 36x16 |
| Switch in the menu bar | 54x24 |
