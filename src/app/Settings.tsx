import { useEffect, useState } from "react";
import { backend, type Settings as SettingsData } from "./backend";
import { useRun } from "./report";
import { Toolbar } from "./Toolbar";
import { Switch } from "../connection/Switch";
import type { AutomaticProxy } from "../automaticProxy";
import type { Update } from "../update";
import { UpdateSettings } from "../update/UpdateSettings";

/**
 * Settings: Open at Login, the Automatic Proxy, updates, versions, and the logs. The app
 * follows the Mac's appearance.
 */
export function Settings({
  automaticProxy,
  update,
  onRestart,
}: {
  automaticProxy: AutomaticProxy;
  update: Update;
  onRestart: () => void;
}) {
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
            <li className="row">
              <span className="row-label">Set the Automatic Proxy</span>
              <span className="row-value secondary">
                {automaticProxy.active ? "In use" : automaticProxy.setting ? "Not in use" : ""}
              </span>
              <Switch
                checked={automaticProxy.setting === true}
                label="Set the Automatic Proxy"
                onChange={(enabled) => run(() => backend.setAutomaticProxy(enabled))}
              />
            </li>
          </ul>
          <p className="note">
            While a connection is on, browsers and other apps that follow the Mac’s Automatic
            Proxy reach your organizations’ addresses through it. The earlier setting comes back
            when the last connection turns off or the app quits.
          </p>
          {automaticProxy.problem && <p className="note problem">{automaticProxy.problem}</p>}
        </section>
        <UpdateSettings update={update} version={settings?.appVersion} onRestart={onRestart} />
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
