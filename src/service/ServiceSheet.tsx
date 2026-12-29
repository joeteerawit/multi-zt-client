import { useEffect, useState } from "react";
import { SERVICE_KINDS, kindName, type Service, type ServiceKind } from ".";
import { asRefusal, backend, type Field, type Problem } from "../app/backend";
import { FieldRow, FormGroup, Sheet } from "../app/Sheet";
import type { Connection } from "../connection";
import { messages } from "../connection/ConnectionFields";

/** What the fields hold while the person types. */
interface ServiceForm {
  kind: ServiceKind | null;
  name: string;
  group: string;
  url: string;
  host: string;
  port: string;
  localPort: string;
}

function formOf(service: Service | undefined): ServiceForm {
  const form: ServiceForm = {
    kind: service?.kind ?? null,
    name: service?.name ?? "",
    group: "",
    url: "",
    host: "",
    port: "",
    localPort: "",
  };
  switch (service?.kind) {
    case "webApp":
      return { ...form, url: service.url, group: service.group ?? "" };
    case "kubernetesCluster":
      return { ...form, url: service.server };
    case "database":
      return {
        ...form,
        host: service.host,
        port: String(service.port),
        localPort: String(service.localPort),
      };
    default:
      return form;
  }
}

/** A port that is not a number is sent as 0, which the app refuses with a message. */
function number(text: string): number {
  return /^\d{1,5}$/.test(text.trim()) ? Number(text.trim()) : 0;
}

function serviceOf(form: ServiceForm, kind: ServiceKind): Service {
  switch (kind) {
    case "webApp": {
      const app = { kind, name: form.name, url: form.url };
      return form.group.trim() ? { ...app, group: form.group } : app;
    }
    case "kubernetesCluster":
      return { kind, name: form.name, server: form.url };
    case "database":
      return {
        kind,
        name: form.name,
        host: form.host,
        port: number(form.port),
        localPort: number(form.localPort),
      };
  }
}

function isFilledIn(form: ServiceForm): boolean {
  const filled = (text: string) => text.trim() !== "";
  switch (form.kind) {
    case null:
      return false;
    case "database":
      return [form.name, form.host, form.port, form.localPort].every(filled);
    default:
      return filled(form.name) && filled(form.url);
  }
}

const HINTS: Record<ServiceKind, string> = {
  webApp:
    "Open shows it in your browser while this connection is on. Its host goes through this connection without adding it to Addresses.",
  database:
    "Clients connect to 127.0.0.1 and the local port while this connection is on. User names and passwords stay in your client.",
  kubernetesCluster:
    "Copy gives a kubectl command that sets this connection’s proxy on the cluster with this server in your kubeconfig.",
};

const DESCRIPTIONS: Record<ServiceKind, string> = {
  webApp: "Opened in the browser",
  database: "A local port for any client",
  kubernetesCluster: "A proxy for kubectl",
};

/**
 * Adds a Service to a Connection, or edits or removes one. When adding, the kind comes
 * first and its fields follow; an edited Service keeps its kind.
 */
export function ServiceSheet({
  connection,
  index,
  onClose,
}: {
  connection: Connection;
  /** The Service being edited. */
  index?: number;
  onClose: () => void;
}) {
  const service = index === undefined ? undefined : connection.services[index];
  const [form, setForm] = useState(() => formOf(service));
  const [problems, setProblems] = useState<Problem[]>([]);
  const [message, setMessage] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [confirmRemove, setConfirmRemove] = useState(false);

  useEffect(() => {
    if (form.kind === "database" && form.localPort === "") {
      backend
        .suggestPort()
        .then((port) =>
          setForm((form) => (form.localPort === "" ? { ...form, localPort: String(port) } : form)),
        );
    }
  }, [form.kind, form.localPort]);

  const run = async (work: () => Promise<unknown>) => {
    if (busy) return;
    setBusy(true);
    try {
      await work();
      onClose();
    } catch (error) {
      const refusal = asRefusal(error);
      setProblems(refusal.problems);
      setMessage(refusal.message);
      setBusy(false);
    }
  };

  if (service && index !== undefined && confirmRemove) {
    return (
      <Sheet
        key="remove"
        title={`Remove ${service.name}?`}
        onCancel={() => setConfirmRemove(false)}
        onSubmit={() => run(() => backend.removeService(connection.id, index, service.name))}
      >
        <p className="sheet-text">
          {service.name} is removed from {connection.name}.
        </p>
        {message && (
          <p className="note problem" role="alert">
            {message}
          </p>
        )}
        <div className="sheet-buttons">
          <span className="spacer" />
          <button type="button" className="push" onClick={() => setConfirmRemove(false)}>
            Cancel
          </button>
          <button type="submit" className="push push-default" disabled={busy}>
            Remove
          </button>
        </div>
      </Sheet>
    );
  }

  const set = (change: Partial<ServiceForm>) => setForm((form) => ({ ...form, ...change }));
  const has = (field: Field) => problems.some((p) => p.field === field);
  const canSave = isFilledIn(form);
  const submit = () => {
    if (!canSave || !form.kind) return;
    const draft = serviceOf(form, form.kind);
    run(() =>
      service && index !== undefined
        ? backend.updateService(connection.id, index, service.name, draft)
        : backend.addService(connection.id, draft),
    );
  };

  return (
    <Sheet
      key="edit"
      title={service ? "Edit Service" : `Add Service to ${connection.name}`}
      onCancel={onClose}
      onSubmit={submit}
    >
      {service ? null : (
        <section>
          <div className="group-heading">
            <h2 id="service-kind-heading">Kind</h2>
          </div>
          <ul className="group" role="radiogroup" aria-labelledby="service-kind-heading">
            {SERVICE_KINDS.map((kind) => (
              <li key={kind} className="row">
                <label className="row-label radio">
                  <input
                    type="radio"
                    name="service-kind"
                    value={kind}
                    checked={form.kind === kind}
                    onChange={() => {
                      set({ kind });
                      setProblems([]);
                    }}
                  />
                  {kindName(kind)}
                </label>
                <span className="row-value secondary">{DESCRIPTIONS[kind]}</span>
              </li>
            ))}
          </ul>
        </section>
      )}
      {form.kind && (
        <FormGroup
          heading={kindName(form.kind)}
          hint={HINTS[form.kind]}
          problems={messages(
            problems,
            "serviceName",
            "serviceGroup",
            "url",
            "host",
            "port",
            "localPort",
            "services",
          )}
        >
          <FieldRow
            id="service-name"
            label="Name"
            value={form.name}
            placeholder={
              form.kind === "webApp"
                ? "Grafana"
                : form.kind === "database"
                  ? "Orders database"
                  : "Staging cluster"
            }
            invalid={has("serviceName")}
            onChange={(name) => set({ name })}
          />
          {form.kind === "webApp" && (
            <>
              <FieldRow
                id="service-url"
                label="Address"
                value={form.url}
                placeholder="https://grafana.internal.acme.example"
                invalid={has("url")}
                onChange={(url) => set({ url })}
              />
              <FieldRow
                id="service-group"
                label="Group"
                value={form.group}
                placeholder="Infra (optional)"
                invalid={has("serviceGroup")}
                onChange={(group) => set({ group })}
              />
            </>
          )}
          {form.kind === "kubernetesCluster" && (
            <FieldRow
              id="service-url"
              label="Server"
              value={form.url}
              placeholder="https://k8s.internal.acme.example:6443"
              invalid={has("url")}
              onChange={(url) => set({ url })}
            />
          )}
          {form.kind === "database" && (
            <>
              <FieldRow
                id="service-host"
                label="Host"
                value={form.host}
                placeholder="orders-db.internal.acme.example"
                invalid={has("host")}
                onChange={(host) => set({ host })}
              />
              <FieldRow
                id="service-port"
                label="Port"
                value={form.port}
                inputMode="numeric"
                placeholder="5432"
                invalid={has("port")}
                onChange={(port) => set({ port })}
              />
              <FieldRow
                id="service-local-port"
                label="Local port"
                value={form.localPort}
                inputMode="numeric"
                invalid={has("localPort")}
                onChange={(localPort) => set({ localPort })}
              />
            </>
          )}
        </FormGroup>
      )}
      {message && (
        <p className="note problem" role="alert">
          {message}
        </p>
      )}
      <div className="sheet-buttons">
        {service && (
          <button type="button" className="push" onClick={() => setConfirmRemove(true)}>
            Remove Service…
          </button>
        )}
        <span className="spacer" />
        <button type="button" className="push" onClick={onClose}>
          Cancel
        </button>
        <button type="submit" className="push push-default" disabled={!canSave || busy}>
          {service ? "Save" : "Add"}
        </button>
      </div>
    </Sheet>
  );
}
