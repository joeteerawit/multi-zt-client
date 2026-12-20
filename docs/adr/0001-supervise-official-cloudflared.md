# Supervise the official cloudflared binary

The app does not implement the Cloudflare Access protocol. It starts and watches the official
`cloudflared` binary, one process per active Connection. The version is pinned in the app and the
binary's SHA-256 checksum is verified before every start, so a swapped or updated binary never
runs. Each Organization gets its own `HOME` inside the app's own directory, shared by all of its
cloudflared processes, so one sign-in covers all its Connections and two Organizations never share
one. cloudflared never reads or writes the person's `~/.cloudflared`, so their own cloudflared setup
keeps working. We do not fork cloudflared: security fixes arrive by moving the pin to a new
upstream release.

## How

- **The pin** is `src-tauri/cloudflared.env`: version, archive checksum and binary checksum.
  `scripts/fetch-cloudflared.sh` downloads the darwin-arm64 release, checks both checksums and
  puts the binary in `src-tauri/resources/`, which is not committed.
- **Shipped as a resource, not as a sidecar.** `tauri build` re-signs `externalBin` sidecars,
  which changes the checksum. A resource is copied as it is: in the built `.app`,
  `Contents/Resources/cloudflared` keeps Cloudflare's Developer ID signature and the pinned
  checksum (checked with `tauri build --debug --bundles app`). In development it is copied to
  `target/debug/`, which Tauri uses as the resource directory.
- **A clean environment.** Each process gets only `HOME` (the Organization's) and
  `PATH=/var/empty`. Inherited `TUNNEL_*` variables would change its flags, and proxy variables
  its route. `/var/empty` holds no `open`, so cloudflared can never open a browser by itself
  ([ADR 0004](0004-sessions.md)).
- **No orphans.** macOS has no parent-death signal. The app starts one helper, its own binary with
  `--watchdog`, and writes the pid of each cloudflared it starts and stops to the helper's stdin.
  When the app ends in any way, `kill -9` included, the kernel closes the pipe; the helper
  terminates the listed processes, kills them two seconds later and exits.

## Considered Options

- **Fork or reimplement the Access client.** Rejected: we would have to follow every upstream
  protocol and security change ourselves.
- **Use whatever cloudflared is on `PATH`.** Rejected: unknown version, and anything that can write
  to `PATH` could replace it.
- **A helper that polls whether the app's pid is still alive.** Rejected: polling adds a delay
  and a pid can be reused; the pipe closes the moment the app is gone.
