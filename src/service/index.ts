/**
 * A destination the person uses through a Connection: a web app, a database or a
 * Kubernetes cluster.
 */
export type Service =
  /** Opened in the browser. */
  | { kind: "webApp"; name: string; url: string }
  /** Reached on `127.0.0.1:localPort`, for clients that cannot use a proxy. */
  | { kind: "database"; name: string; host: string; port: number; localPort: number }
  /** Reached through the Connection's local proxy. */
  | { kind: "kubernetesCluster"; name: string; server: string };

export function serviceKind(service: Service): string {
  switch (service.kind) {
    case "webApp":
      return "Web app";
    case "database":
      return "Database";
    case "kubernetesCluster":
      return "Kubernetes";
  }
}

/**
 * The address shown for a Service. A database shows where it is, not a local port: local
 * ports for databases are not built yet.
 */
export function serviceAddress(service: Service, proxyPort: number): string {
  switch (service.kind) {
    case "webApp":
      return hostOf(service.url);
    case "database":
      return `${service.host}:${service.port}`;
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

export function serviceCount(count: number): string {
  if (count === 0) return "No services";
  return count === 1 ? "1 service" : `${count} services`;
}
