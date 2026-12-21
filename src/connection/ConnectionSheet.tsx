import { useEffect, useState } from "react";
import type { Connection } from ".";
import { asRefusal, backend, type Problem } from "../app/backend";
import { Sheet } from "../app/Sheet";
import type { Organization } from "../organization";
import { serviceCount } from "../service";
import { ConnectionFields, draftOf, emptyForm, formOf, isFilledIn } from "./ConnectionFields";

/** Adds a Connection to an Organization, or edits or removes one. */
export function ConnectionSheet({
  organization,
  connection,
  onClose,
}: {
  organization: Organization;
  connection?: Connection;
  onClose: () => void;
}) {
  const editing = connection !== undefined;
  const [form, setForm] = useState(connection ? formOf(connection) : emptyForm(null));
  const [problems, setProblems] = useState<Problem[]>([]);
  const [message, setMessage] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [confirmRemove, setConfirmRemove] = useState(false);

  useEffect(() => {
    if (!editing) {
      // Only into an empty field: the person may have typed a port meanwhile.
      backend
        .suggestPort()
        .then((port) =>
          setForm((form) => (form.port === "" ? { ...form, port: String(port) } : form)),
        );
    }
  }, [editing]);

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

  const submit = () =>
    run(() =>
      connection
        ? backend.updateConnection(organization.id, connection.id, draftOf(form))
        : backend.addConnection(organization.id, draftOf(form)),
    );

  if (connection && confirmRemove) {
    return (
      <Sheet
        key="remove"
        title={`Remove ${connection.name}?`}
        onCancel={() => setConfirmRemove(false)}
        onSubmit={() => run(() => backend.removeConnection(organization.id, connection.id))}
      >
        <p className="sheet-text">
          {connection.name} is turned off and removed from {organization.name}, with its
          services.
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

  const canSave = isFilledIn(form);
  return (
    <Sheet
      key="edit"
      title={editing ? "Edit Connection" : `Add Connection to ${organization.name}`}
      onCancel={onClose}
      onSubmit={() => canSave && submit()}
    >
      <ConnectionFields heading="Connection" form={form} onChange={setForm} problems={problems} />
      {form.services.length > 0 && (
        <p className="note sheet-note">{serviceCount(form.services.length)} kept as they are.</p>
      )}
      {message && (
        <p className="note problem" role="alert">
          {message}
        </p>
      )}
      <div className="sheet-buttons">
        {editing && organization.connections.length > 1 && (
          <button type="button" className="push" onClick={() => setConfirmRemove(true)}>
            Remove Connection…
          </button>
        )}
        <span className="spacer" />
        <button type="button" className="push" onClick={onClose}>
          Cancel
        </button>
        <button type="submit" className="push push-default" disabled={!canSave || busy}>
          {editing ? "Save" : "Add"}
        </button>
      </div>
    </Sheet>
  );
}
