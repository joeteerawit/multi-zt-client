# Supervise the official cloudflared binary

The app does not implement the Cloudflare Access protocol. It starts and watches the official
`cloudflared` binary, one process per active Connection. The version is pinned in the app and the
binary's SHA-256 checksum is verified before every start, so a swapped or updated binary never
runs. Each Organization gets its own `HOME` inside the app's own directory, shared by all of its
cloudflared processes, so one sign-in covers all its Connections and two Organizations never share
one. cloudflared never reads or writes the person's `~/.cloudflared`, so their own cloudflared setup
keeps working. We do not fork cloudflared: security fixes arrive by moving the pin to a new
upstream release.

## Considered Options

- **Fork or reimplement the Access client.** Rejected: we would have to follow every upstream
  protocol and security change ourselves.
- **Use whatever cloudflared is on `PATH`.** Rejected: unknown version, and anything that can write
  to `PATH` could replace it.
