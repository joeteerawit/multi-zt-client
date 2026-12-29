# Profile format

A Profile is the file an administrator hands out so a person can add an Organization without typing
its Connections and Services. It is JSON and holds no secrets: no tokens, passwords or keys. The
person signs in after importing it.

## Version 1 sample

```json
{
  "version": 1,
  "organization": {
    "name": "Acme",
    "connections": [
      {
        "name": "Nonprod",
        "hostname": "connect-nonprod.acme.example",
        "localPort": 41001,
        "addressPatterns": ["*.internal.acme.example"],
        "services": [
          {
            "kind": "webApp",
            "name": "Grafana",
            "url": "https://grafana-nonprod.internal.acme.example",
            "group": "Infra"
          },
          {
            "kind": "database",
            "name": "Orders database",
            "host": "orders-db-nonprod.internal.acme.example",
            "port": 5432,
            "localPort": 15432
          },
          {
            "kind": "kubernetesCluster",
            "name": "Staging cluster",
            "server": "https://k8s-staging.internal.acme.example:6443"
          }
        ]
      },
      {
        "name": "Prod",
        "hostname": "connect-prod.acme.example",
        "localPort": 41002,
        "addressPatterns": [
          "grafana-prod.internal.acme.example",
          "orders-db-prod.internal.acme.example"
        ],
        "services": [
          {
            "kind": "webApp",
            "name": "Grafana",
            "url": "https://grafana-prod.internal.acme.example"
          },
          {
            "kind": "database",
            "name": "Orders database",
            "host": "orders-db-prod.internal.acme.example",
            "port": 5432,
            "localPort": 15433
          }
        ]
      }
    ]
  }
}
```

The same sample is the test fixture
[`src-tauri/src/profile/sample-v1.json`](../src-tauri/src/profile/sample-v1.json). A Rust test
parses it and fails if the block above differs from it, so this page and the parser cannot drift.

`grafana-prod.internal.acme.example` matches the Nonprod wildcard and the Prod full name. The most
specific pattern wins, so it goes through Prod ([ADR 0003](adr/0003-proxy-auto-config.md)).

## Fields

| Field | Type | Meaning |
| --- | --- | --- |
| `version` | number | Format version. Only `1` exists. |
| `organization.name` | string | Name shown in this app only. |
| `organization.connections` | array | One or more Connections. |
| `connections[].name` | string | Name of the Connection, for example `Nonprod`. |
| `connections[].hostname` | string | The Access hostname the administrator published for this Connection. |
| `connections[].localPort` | number | Loopback port of the Connection's local proxy. |
| `connections[].addressPatterns` | array of strings | Full names (`grafana.internal.acme.example`) or wildcards (`*.internal.acme.example`) sent through this Connection. A wildcard matches names under it at any depth, not the name itself. |
| `connections[].services` | array | Services reached through this Connection. |

Each Service has a `kind` and a `name`, plus fields for its kind:

| `kind` | Fields | Shown as |
| --- | --- | --- |
| `webApp` | `url` (`http` or `https`), optional `group` (at most 64 characters) | Opened in the browser. Its host goes through the Connection. Web apps with the same `group` are listed under one heading. Versions before 0.1.3 refuse a file with `group`. |
| `database` | `host` (a name or an IPv4 or IPv6 address), `port`, `localPort` (1024 or higher) | `127.0.0.1:localPort`, which the app forwards to `host:port` through the Connection, for clients that cannot use a proxy. |
| `kubernetesCluster` | `server` (`https`) | The Connection's proxy, `socks5://127.0.0.1:<localPort>`. Its host goes through the Connection. |

The host of a web app or a Kubernetes cluster counts as a full-name Address Pattern of its
Connection, so it does not need to be listed in `addressPatterns` too.

## Importing it again

A Profile whose `organization.name` is already in the app replaces that Organization, after a
confirmation (since 0.1.4). The Session stays. A Connection with the same name, or else the same
hostname, keeps its switch and restarts only if its hostname or port changed. Connections that are
not in the file are removed, new ones start switched off, and changes the person made are lost.

## Rules

- Unknown fields are rejected, at every level. A typo fails the import instead of being ignored.
- Unknown versions are rejected. The version is checked first, so a file from a newer app says
  "unsupported profile version N" instead of naming a field this build does not know.
- A Profile holds no runtime state: `session` on the organization and `state` on a Connection are
  rejected like any other unknown field.
- Saving fails if an address pattern or the host of a web app or Kubernetes cluster is already
  used by another Connection, if a local port is already used by a Connection or a database, or
  if one Connection has two Services with the same name
  ([ADR 0003](adr/0003-proxy-auto-config.md)).
- A Service holds no user name or password: URLs with them are rejected.
