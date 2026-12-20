# Route with the macOS Automatic Proxy

When a Connection turns on, the app sets the macOS Automatic Proxy to its own proxy auto-config
(PAC) file, and it restores the previous value when the last Connection turns off or the app quits.
This way browsers and other system-proxy clients pick the right Connection for each name without
any per-app setup, and everything else goes straight to the internet.

## Rules

- **Do not overwrite another proxy.** If the Mac already has an Automatic Proxy or a manual proxy
  that the app did not set, the app warns and leaves it alone.
- **The most specific pattern wins.** A full name beats a wildcard, and a longer wildcard beats a
  shorter one, so `grafana-prod.internal.acme.example` in Prod wins over `*.internal.acme.example`
  in Nonprod.
- **One pattern, one Connection.** The same Address Pattern in two Connections cannot be saved,
  because the route would depend on order.
- **No direct fallback for internal names.** A name that matches an Address Pattern goes only
  through its Connection. If the Connection is down, the request fails instead of leaving over the
  internet.

## Consequences

- The app must restore the previous proxy on every exit path it controls. A crash can leave the
  Mac pointing at a PAC file nobody serves, so the next start has to check for that and repair it.
- Clients that ignore the system proxy (for example `psql`) need a database Service with a local
  port instead.
