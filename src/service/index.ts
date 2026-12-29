/**
 * A destination the person uses through a Connection: a web app, a database or a
 * Kubernetes cluster.
 */
export type Service =
  /** Opened in the browser. Its host goes through the Connection. `group` is its heading. */
  | { kind: "webApp"; name: string; url: string; group?: string }
  /** Reached on `127.0.0.1:localPort`, which the app forwards through the Connection. */
  | { kind: "database"; name: string; host: string; port: number; localPort: number }
  /** Reached through the Connection's local proxy. Its host goes through the Connection. */
  | { kind: "kubernetesCluster"; name: string; server: string };

export type ServiceKind = Service["kind"];

export const SERVICE_KINDS: ServiceKind[] = ["webApp", "database", "kubernetesCluster"];

export function kindName(kind: ServiceKind): string {
  switch (kind) {
    case "webApp":
      return "Web app";
    case "database":
      return "Database";
    case "kubernetesCluster":
      return "Kubernetes";
  }
}

export function serviceKind(service: Service): string {
  return kindName(service.kind);
}

/**
 * The address shown for a Service: a web app's host, a database's local port, and the
 * Connection's proxy for a Kubernetes cluster.
 */
export function serviceAddress(service: Service, proxyPort: number): string {
  switch (service.kind) {
    case "webApp":
      return hostOf(service.url);
    case "database":
      return `127.0.0.1:${service.localPort}`;
    case "kubernetesCluster":
      return `socks5://127.0.0.1:${proxyPort}`;
  }
}

function hostOf(url: string): string {
  try {
    return new URL(url).host;
  } catch {
    return url;
  }
}

/**
 * The indexes of `services` under their groups, in the order the groups first appear.
 * Services without a group come first. "infra" and "Infra" are one group.
 */
export function serviceGroups(services: Service[]): { name: string | null; indexes: number[] }[] {
  const groups = new Map<string, { name: string | null; indexes: number[] }>([
    ["", { name: null, indexes: [] }],
  ]);
  services.forEach((service, index) => {
    const name = service.kind === "webApp" ? (service.group ?? "") : "";
    const key = name.toLowerCase();
    if (!groups.has(key)) groups.set(key, { name, indexes: [] });
    groups.get(key)?.indexes.push(index);
  });
  return [...groups.values()].filter((group) => group.indexes.length > 0);
}

export function serviceCount(count: number): string {
  if (count === 0) return "No services";
  return count === 1 ? "1 service" : `${count} services`;
}
