import { useLayoutEffect, useRef } from "react";
import { backend, useView } from "./backend";
import { useRun } from "./report";
import { stateText, switchedOn, type Connection } from "../connection";
import { Switch } from "../connection/Switch";
import type { Organization } from "../organization";

/** The secondary text of a row: the Organization, and what the Connection is doing. */
function detail(organization: Organization, connection: Connection): string {
  const needsSignIn =
    organization.session === "signedOut" ||
    organization.session === "ended" ||
    (organization.session === "active" && connection.needsSignIn);
  if (needsSignIn) return `${organization.name}, sign in again`;
  if (organization.signInConnectionId === connection.id) return `${organization.name}, signing in…`;
  const text = stateText(connection.state);
  return text ? `${organization.name}, ${text}` : organization.name;
}

/** The menu bar popover: a switch per Connection, open the window, quit. */
export function Menu() {
  const view = useView();
  const run = useRun();
  const panel = useRef<HTMLDivElement>(null);

  useLayoutEffect(() => {
    if (panel.current) backend.fitMenu(panel.current.getBoundingClientRect().height);
  });

  if (!view) return null;
  const rows = view.organizations.flatMap((organization) =>
    organization.connections.map((connection) => ({ organization, connection })),
  );
  return (
    <div ref={panel} className="glass popover">
      <h1 className="popover-title">Multi ZT Client</h1>
      {rows.length === 0 && <p className="popover-empty">No organizations yet</p>}
      <ul className="popover-list">
        {rows.map(({ organization, connection }) => {
          const usable =
            organization.session === "active" &&
            !connection.needsSignIn &&
            organization.signInConnectionId !== connection.id;
          const text = detail(organization, connection);
          return (
            <li key={connection.id} className="popover-row">
              <div>
                {connection.name}
                <p className="popover-detail">{text}</p>
              </div>
              <Switch
                size="menu"
                checked={switchedOn(connection.state)}
                label={`${organization.name}, ${connection.name}`}
                disabled={!usable}
                onChange={(on) => run(() => backend.setConnectionOn(connection.id, on))}
              />
            </li>
          );
        })}
      </ul>
      <div className="popover-actions">
        {view.update.ready && (
          <button type="button" className="item" onClick={() => run(backend.reviewUpdate)}>
            Restart to Update…
          </button>
        )}
        <button type="button" className="item" onClick={() => run(backend.showMainWindow)}>
          Open Multi ZT Client
        </button>
        <button type="button" className="item" onClick={() => run(backend.quit)}>
          Quit and Disconnect All
        </button>
      </div>
    </div>
  );
}
