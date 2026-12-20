# multi-zt-client

Desktop client for people who work in several Cloudflare Zero Trust organizations at the same time.

**Status:** proof of concept. No app code yet.

## Idea

One `cloudflared access tcp` process per organization, each on its own loopback port. On the server side, each
organization publishes one hostname behind Cloudflare Access whose tunnel ingress is `socks-proxy`, so the local port
is a SOCKS5 proxy into that organization's private network.

```text
Desktop UI (Tauri 2 + React)
 ├─ cloudflared access tcp -> 127.0.0.1:41001 (SOCKS5) -> organization A
 └─ cloudflared access tcp -> 127.0.0.1:41002 (SOCKS5) -> organization B
```

- Browsers pick the organization with a PAC file; everything else goes direct.
- Overlapping private CIDRs do not conflict, because each organization has its own port.
- Destinations are limited at the connector with `ipRules`, which deny by default.

## Limits

- TCP only: no UDP, no ICMP.
- Access policies that require Gateway or WARP device posture will not pass, because the device is not enrolled in WARP.
- Clients without SOCKS support (for example `psql`) need a local port forward on top of the proxy.

Not affiliated with Cloudflare.
