import { resultTime, updateText, type Update } from ".";
import { backend } from "../app/backend";
import { useRun } from "../app/report";
import { Switch } from "../connection/Switch";

/** The Updates group in Settings: the automatic check, Check Now and the last result. */
export function UpdateSettings({
  update,
  version,
  onRestart,
}: {
  update: Update;
  version: string | undefined;
  onRestart: () => void;
}) {
  const run = useRun();
  const busy = update.activity === "checking" || update.activity === "downloading";
  const showTime =
    update.result !== null && update.activity !== "checking" && update.activity !== "downloading";
  return (
    <section aria-label="Updates">
      <div className="group-heading">
        <h2>Updates</h2>
      </div>
      <ul className="group">
        <li className="row">
          <span className="row-label">Check automatically</span>
          <span className="spacer" />
          <Switch
            checked={update.automatic}
            label="Check for updates automatically"
            onChange={(enabled) => run(() => backend.setAutomaticUpdateCheck(enabled))}
          />
        </li>
        <li className="row update-row">
          <div className="update-status">
            <span className="row-label">Multi ZT Client {version}</span>
            <span className="secondary" role="status">
              {updateText(update)}
            </span>
            {showTime && update.result && !update.blocked && (
              <span className="secondary">{resultTime(update.result.at)}</span>
            )}
          </div>
          <span className="spacer" />
          {update.ready ? (
            <button type="button" className="push" onClick={onRestart}>
              Restart to Update…
            </button>
          ) : (
            <button
              type="button"
              className="push"
              disabled={busy || update.activity === "installing" || update.blocked !== null}
              onClick={() => run(backend.checkForUpdates)}
            >
              Check Now
            </button>
          )}
        </li>
      </ul>
      <p className="note">
        While this is on, the app asks GitHub once a day whether there is a newer version. It
        asks directly, not through your connections. A new version downloads in the background
        and is installed only when you choose Restart to Update.
      </p>
    </section>
  );
}
