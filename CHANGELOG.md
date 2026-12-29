# Changelog

What changed in each release of Multi ZT Client. `make release` copies the section of a version
into its GitHub release and into the notes the app shows before it updates.

## 0.1.4

- Importing a profile file of an organization you already have updates it: its connections,
  addresses and services become what the file says, and you stay signed in.

## 0.1.3

- Web apps can have a group, such as Infra, App or API. Each connection lists its web apps under
  their groups. A profile file can set the group too; earlier versions refuse such a file.
- A new logo, in the Dock and in the menu bar.
- A long list of organizations scrolls in the sidebar, so Settings stays in reach, and a long
  list of connections scrolls in the menu bar.

## 0.1.2

- An update that is larger than expected now stops downloading at once, instead of after it
  has all arrived.
- A local port you typed for a connection is no longer replaced by the suggested one.
- Return now presses the main button in the Automatic Proxy and Restart to Update questions;
  Remove questions still default to Cancel.

## 0.1.1

- A small release to try automatic updates: Multi ZT Client 0.1.0 finds it, downloads it and
  installs it when you choose Restart to Update. Nothing else changes.

## 0.1.0

The first release, for Macs with Apple silicon and macOS 15 or later.

- Stay connected to several Cloudflare Zero Trust organizations at the same time, each with its
  own sign-in in your browser.
- Turn each connection on and off with its switch, in the window or in the menu bar.
- With your yes, browsers reach your organizations' addresses through the right connection by
  their names; everything else goes straight to the internet.
- Databases get a local port for any client; web apps open with Open, and Copy gives an address
  or a kubectl command.
- Checks for a new version once a day and installs it only when you choose Restart to Update.
