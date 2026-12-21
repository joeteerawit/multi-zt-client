import { useState } from "react";
import type { Update } from ".";
import { asRefusal, backend } from "../app/backend";
import { Sheet } from "../app/Sheet";

/**
 * Restart to Update: the new version and its notes, as plain text, before anything happens.
 * Restarting installs it first; if that fails, the app keeps running and the sheet says why.
 */
export function UpdateSheet({
  ready,
  onClose,
}: {
  ready: NonNullable<Update["ready"]>;
  onClose: () => void;
}) {
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<string | null>(null);

  const restart = async () => {
    if (busy) return;
    setBusy(true);
    setMessage(null);
    try {
      await backend.restartToUpdate();
    } catch (error) {
      setMessage(asRefusal(error).message);
      setBusy(false);
    }
  };
  const later = () => {
    if (!busy) onClose();
  };

  return (
    <Sheet title={`Update to version ${ready.version}`} onCancel={later} onSubmit={restart}>
      {ready.notes && (
        <section aria-labelledby="release-notes-title">
          <div className="group-heading">
            <h2 id="release-notes-title">What’s new</h2>
          </div>
          <div className="release-notes" tabIndex={0} role="region" aria-label="What’s new">
            {ready.notes}
          </div>
        </section>
      )}
      <p className="sheet-text">
        Multi ZT Client quits, puts the new version in its place and opens again. Connections
        that are on turn off for a moment and come back on.
      </p>
      {busy && (
        <p className="note" role="status">
          Installing…
        </p>
      )}
      {message && (
        <p className="note problem" role="alert">
          {message}
        </p>
      )}
      <div className="sheet-buttons">
        <span className="spacer" />
        <button type="button" className="push" disabled={busy} onClick={later}>
          Later
        </button>
        <button type="submit" className="push push-default" data-initial-focus disabled={busy}>
          Restart to Update
        </button>
      </div>
    </Sheet>
  );
}
