import type { ConnectionDraft } from ".";
import type { Field, Problem } from "../app/backend";
import { FieldRow, FormGroup } from "../app/Sheet";
import type { Service } from "../service";

/** What the Connection fields hold while the person types. */
export interface ConnectionForm {
  name: string;
  hostname: string;
  port: string;
  addresses: string;
  /** Kept as they came, from a Profile or the saved Connection. */
  services: Service[];
}

export function emptyForm(port: number | null): ConnectionForm {
  return {
    name: "",
    hostname: "",
    port: port === null ? "" : String(port),
    addresses: "",
    services: [],
  };
}

export function formOf(draft: ConnectionDraft): ConnectionForm {
  return {
    name: draft.name,
    hostname: draft.hostname,
    port: String(draft.localPort),
    addresses: draft.addressPatterns.join("\n"),
    services: draft.services,
  };
}

/** The draft the app checks. A port that is not a number is sent as 0, which it refuses. */
export function draftOf(form: ConnectionForm): ConnectionDraft {
  const port = /^\d{1,5}$/.test(form.port.trim()) ? Number(form.port.trim()) : 0;
  return {
    name: form.name,
    hostname: form.hostname,
    localPort: port,
    addressPatterns: form.addresses
      .split("\n")
      .map((line) => line.trim())
      .filter((line) => line !== ""),
    services: form.services,
  };
}

/** Whether the required fields have something in them, so the default button can work. */
export function isFilledIn(form: ConnectionForm): boolean {
  return form.name.trim() !== "" && form.hostname.trim() !== "" && form.port.trim() !== "";
}

export function messages(problems: Problem[], ...fields: Field[]): string[] {
  return problems.filter((p) => fields.includes(p.field)).map((p) => p.message);
}

/** Name, Hostname, Local port, and the Addresses: the fields of a Connection. */
export function ConnectionFields({
  heading,
  form,
  onChange,
  problems,
}: {
  heading: string;
  form: ConnectionForm;
  onChange: (form: ConnectionForm) => void;
  problems: Problem[];
}) {
  const set = (change: Partial<ConnectionForm>) => onChange({ ...form, ...change });
  const has = (field: Field) => problems.some((p) => p.field === field);
  return (
    <>
      <FormGroup
        heading={heading}
        hint="Your administrator gives you the hostname. Change the port only if another app uses it."
        problems={messages(problems, "connectionName", "hostname", "localPort", "services")}
      >
        <FieldRow
          id="connection-name"
          label="Name"
          value={form.name}
          placeholder="Nonprod"
          invalid={has("connectionName")}
          onChange={(name) => set({ name })}
        />
        <FieldRow
          id="connection-hostname"
          label="Hostname"
          value={form.hostname}
          placeholder="connect.acme.example"
          invalid={has("hostname")}
          onChange={(hostname) => set({ hostname })}
        />
        <FieldRow
          id="connection-port"
          label="Local port"
          value={form.port}
          inputMode="numeric"
          invalid={has("localPort")}
          onChange={(port) => set({ port })}
        />
      </FormGroup>
      <FormGroup
        heading="Addresses"
        hint="One per line. The most specific address wins. Everything else stays direct."
        problems={messages(problems, "addressPatterns")}
      >
        <li className="row row-area">
          <textarea
            id="connection-addresses"
            className="addresses"
            aria-label="Addresses to send through this connection"
            rows={3}
            value={form.addresses}
            placeholder="*.internal.acme.example"
            aria-invalid={has("addressPatterns") || undefined}
            spellCheck={false}
            autoCapitalize="off"
            autoCorrect="off"
            onChange={(event) => set({ addresses: event.target.value })}
          />
        </li>
      </FormGroup>
    </>
  );
}
