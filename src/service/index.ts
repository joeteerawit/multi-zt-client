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
