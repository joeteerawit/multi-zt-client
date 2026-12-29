import { useEffect, useState } from "react";
import type { Organization, OrganizationDraft } from ".";
import { asRefusal, backend, type Problem } from "../app/backend";
import { FieldRow, FormGroup, Sheet } from "../app/Sheet";
import {
  ConnectionFields,
  draftOf,
  emptyForm,
  formOf,
  isFilledIn,
  messages,
  type ConnectionForm,
} from "../connection/ConnectionFields";
import type { ConnectionDraft } from "../connection";

/**
 * The Add Organization sheet, which also edits an Organization's name and removes it.
 * An imported Profile fills it in; the fields stay editable, and the Profile's other
 * Connections and its Services are kept. A Profile with the name of an Organization that is
 * already here replaces that one, after a confirmation.
 */
export function OrganizationSheet({
  organization,
  onClose,
  onAdded,
  onRemoved,
}: {
  organization?: Organization;
  onClose: () => void;
  onAdded: (id: string) => void;
  onRemoved: () => void;
}) {
  const editing = organization !== undefined;
  const [name, setName] = useState(organization?.name ?? "");
  const [first, setFirst] = useState<ConnectionForm>(emptyForm(null));
  const [others, setOthers] = useState<ConnectionDraft[]>([]);
  const [problems, setProblems] = useState<Problem[]>([]);
  const [message, setMessage] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [confirmRemove, setConfirmRemove] = useState(false);
  const [replacement, setReplacement] = useState<{ id: string; draft: OrganizationDraft } | null>(
    null,
  );

  useEffect(() => {
    if (!editing) {
      // Only into an empty field: the person may have typed a port meanwhile.
      backend
        .suggestPort()
        .then((port) =>
          setFirst((form) => (form.port === "" ? { ...form, port: String(port) } : form)),
        );
    }
  }, [editing]);

  const refused = (error: unknown) => {
    const refusal = asRefusal(error);
    setProblems(refusal.problems);
    setMessage(refusal.message);
    setBusy(false);
  };

  const importProfile = async () => {
    try {
      const imported = await backend.importProfile();
      if (!imported) return;
      setProblems(imported.problems);
      setMessage(null);
      const draft = imported.organization;
      if (draft && imported.replaces) {
        setReplacement({ id: imported.replaces, draft });
        return;
      }
      if (draft && draft.connections.length > 0) {
        setName(draft.name);
        setFirst(formOf(draft.connections[0]));
        setOthers(draft.connections.slice(1));
      }
    } catch (error) {
      refused(error);
    }
  };

  const submit = async () => {
    if (busy) return;
    setBusy(true);
    try {
      if (organization) {
        await backend.renameOrganization(organization.id, name);
        onClose();
      } else {
        const id = await backend.addOrganization({
          name,
          connections: [draftOf(first), ...others],
        });
        onAdded(id);
      }
    } catch (error) {
      refused(error);
    }
  };

  const remove = async () => {
    if (!organization || busy) return;
    setBusy(true);
    try {
      await backend.removeOrganization(organization.id);
      onRemoved();
    } catch (error) {
      refused(error);
    }
  };

  if (organization && confirmRemove) {
    return (
      <Sheet
        key="remove"
        title={`Remove ${organization.name}?`}
        onCancel={() => setConfirmRemove(false)}
        onSubmit={remove}
      >
        <p className="sheet-text">
          This turns off its connections and deletes its sign-in from this Mac. You can add it
          again later.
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

  if (replacement) {
    const { id, draft } = replacement;
    const replace = async () => {
      if (busy) return;
      setBusy(true);
      try {
        await backend.replaceOrganization(id, draft);
        onAdded(id);
      } catch (error) {
        refused(error);
      }
    };
    const back = () => {
      setReplacement(null);
      setProblems([]);
      setMessage(null);
    };
    return (
      <Sheet key="replace" title={`Update ${draft.name}?`} onCancel={back} onSubmit={replace}>
        <p className="sheet-text">
          {draft.name} is already here. Its connections, addresses and services become what the file
          says, and changes you made to them are lost. You stay signed in.
        </p>
        {[...problems.map((problem) => problem.message), ...(message ? [message] : [])].map((text) => (
          <p key={text} className="note problem" role="alert">
            {text}
          </p>
        ))}
        <div className="sheet-buttons">
          <span className="spacer" />
          <button type="button" className="push" onClick={back}>
            Cancel
          </button>
          <button
            type="submit"
            className="push push-default"
            disabled={busy || problems.length > 0}
          >
            Update
          </button>
        </div>
      </Sheet>
    );
  }

  const services = first.services.length + others.reduce((n, c) => n + c.services.length, 0);
  const canSave = editing ? name.trim() !== "" : name.trim() !== "" && isFilledIn(first);

  return (
    <Sheet
      key="edit"
      title={editing ? "Edit Organization" : "Add Organization"}
      onCancel={onClose}
      onSubmit={() => canSave && submit()}
    >
      <FormGroup
        heading="Organization"
        hint="Shown in this app only."
        problems={messages(problems, "organizationName")}
      >
        <FieldRow
          id="organization-name"
          label="Name"
          value={name}
          placeholder="Acme"
          invalid={problems.some((p) => p.field === "organizationName")}
          onChange={setName}
        />
      </FormGroup>
      {!editing && (
        <ConnectionFields
          heading="First Connection"
          form={first}
          onChange={setFirst}
          problems={problems}
        />
      )}
      {!editing && (others.length > 0 || services > 0) && (
        <p className="note sheet-note">
          {others.length > 0 &&
            `The profile also adds ${others.map((c) => c.name).join(", ")}. `}
          {services > 0 && `Its ${services === 1 ? "service is" : `${services} services are`} kept.`}
        </p>
      )}
      {messages(problems, "profile").map((problem) => (
        <p key={problem} className="note problem" role="alert">
          {problem}
        </p>
      ))}
      {message && (
        <p className="note problem" role="alert">
          {message}
        </p>
      )}
      <div className="sheet-buttons">
        {editing ? (
          <button type="button" className="push" onClick={() => setConfirmRemove(true)}>
            Remove Organization…
          </button>
        ) : (
          <button type="button" className="push" onClick={importProfile}>
            Import from File…
          </button>
        )}
        <span className="spacer" />
        <button type="button" className="push" onClick={onClose}>
          Cancel
        </button>
        <button type="submit" className="push push-default" disabled={!canSave || busy}>
          {editing ? "Save" : "Add and Sign In"}
        </button>
      </div>
    </Sheet>
  );
}
