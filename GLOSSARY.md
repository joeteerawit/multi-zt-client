# Multi ZT Client

A desktop client for people who work in several Zero Trust organizations at the same time. These
are the words the app, the code and the docs use for what the person signs in to and reaches.

## Language

### Organizations

**Organization**:
A Zero Trust organization the person signs in to. Has a name and one or more Connections.
_Avoid_: Account, tenant, team, org

**Session**:
The sign-in state of an Organization: signed out, signing in, active or ended.
_Avoid_: Login, token, auth

### Connections

**Connection**:
A named way into an Organization, for example Nonprod. Has a hostname, a local port, Address
Patterns, Services, and a state: off, connecting, on, reconnecting, failed or port in use.
_Avoid_: Tunnel, proxy, environment, profile

**Address Pattern**:
A full name or a wildcard that sends a destination through a Connection.
_Avoid_: Domain, route, rule, host filter

**Service**:
A destination the person uses through a Connection, such as a web app, a database or a Kubernetes
cluster.
_Avoid_: Resource, application, target, endpoint

### Sharing

**Profile**:
The importable file describing an Organization, its Connections and Services, without secrets.
_Avoid_: Config, settings file, connection file
