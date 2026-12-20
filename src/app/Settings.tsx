import { useEffect, useState } from "react";
import { backend, type Settings as SettingsData } from "./backend";
import { useRun } from "./report";
import { Toolbar } from "./Toolbar";
import { Switch } from "../connection/Switch";

/** Settings: Open at Login, versions, and the logs. The app follows the Mac's appearance. */
export function Settings() {
  const run = useRun();
  const [settings, setSettings] = useState<SettingsData | null>(null);
  useEffect(() => {
    backend.settings().then(setSettings);
  }, []);

  const setOpenAtLogin = (enabled: boolean) =>
    run(async () => {
      await backend.setOpenAtLogin(enabled);
      setSettings(await backend.settings());
    });

  return (
    <>
      <Toolbar title="Settings" />
      <main className="page">
        <section aria-label="General">
          <div className="group-heading">
            <h2>General</h2>
          </div>
          <ul className="group">
            <li className="row">
              <span className="row-label">Open at login</span>
              <span className="spacer" />
              {settings && (
                <Switch
                  checked={settings.openAtLogin}
                  label="Open at login"
                  onChange={setOpenAtLogin}
                />
              )}
            </li>
          </ul>
        </section>
        <section aria-label="About">
          <div className="group-heading">
            <h2>About</h2>
          </div>
          <ul className="group">
            <li className="row">
              <span className="row-label">Multi ZT Client</span>
              <span className="row-value">{settings?.appVersion}</span>
            </li>
            <li className="row">
              <span className="row-label">cloudflared</span>
              <span className="row-value">{settings?.cloudflaredVersion}</span>
            </li>
          </ul>
        </section>
        <section aria-label="Logs">
          <div className="group-heading">
            <h2>Logs</h2>
          </div>
          <ul className="group">
            <li className="row">
              <span className="row-label">Log folder</span>
              <span className="spacer" />
              <button type="button" className="push" onClick={() => run(backend.showLogs)}>
                Show Logs
              </button>
            </li>
          </ul>
          <p className="note">Logs never hold tokens or sign-in links.</p>
        </section>
      </main>
    </>
  );
}
