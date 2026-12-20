# One Connection per permission boundary

Cloudflare Access sees only the proxy hostname. It does not see which destination the person asks
for through the SOCKS proxy behind it, so an Access policy can only allow or deny the whole
hostname. Each permission boundary, for example Nonprod and Prod, is therefore its own Connection
with its own hostname and its own local port. An Organization groups the Connections that share one
sign-in.

## Considered Options

- **One hostname per Organization, with destinations filtered behind it.** Rejected: Access cannot
  tell Nonprod traffic from Prod traffic on the same hostname, and the connector's IP rules apply
  to everyone who passes Access, whoever they are.

## Consequences

- A new permission boundary needs a new hostname from the administrator, not only a new policy.
- The person runs one local port per Connection they turn on.
