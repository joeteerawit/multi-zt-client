import { useState } from "react";
import { asRefusal, backend } from "../app/backend";
import { Sheet } from "../app/Sheet";

/**
 * Asked once, the first time a Connection is on: may the app set the Mac's Automatic Proxy?
 * Until the person answers, nothing is changed. Escape and Don't Change both say no.
 */
export function AutomaticProxyQuestion() {
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<string | null>(null);

  const answer = async (enabled: boolean) => {
    if (busy) return;
    setBusy(true);
    try {
      await backend.setAutomaticProxy(enabled);
    } catch (error) {
      setMessage(asRefusal(error).message);
      setBusy(false);
    }
  };

  return (
    <Sheet
      title="Let browsers use your connections?"
      onCancel={() => answer(false)}
      onSubmit={() => answer(true)}
    >
      <p className="sheet-text">
        Multi ZT Client can set the Mac’s Automatic Proxy while a connection is on. Browsers and
        other apps that follow it then reach your organizations’ addresses through the right
        connection. Everything else stays direct.
      </p>
      <p className="sheet-text">
        The earlier setting comes back when the last connection turns off or the app quits. You
        can change this in Settings.
      </p>
      {message && (
        <p className="note problem" role="alert">
          {message}
        </p>
      )}
      <div className="sheet-buttons">
        <span className="spacer" />
        <button type="button" className="push" disabled={busy} onClick={() => answer(false)}>
          Don’t Change
        </button>
        <button type="submit" className="push push-default" data-initial-focus disabled={busy}>
          Set Automatic Proxy
        </button>
      </div>
    </Sheet>
  );
}
