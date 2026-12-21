import type { Organization } from ".";
import { connectionsOn, sessionText } from ".";
import { ToolButton, ToolGroup, Toolbar } from "../app/Toolbar";
import { PlusIcon } from "../app/icons";
import { ConnectionControl, connectionStatus } from "../connection/ConnectionControl";
import { serviceCount } from "../service";

/** Every Organization with its Connections and their switches. */
export function Overview({
  organizations,
  updateReady,
  onAdd,
  onRestart,
}: {
  organizations: Organization[];
  /** An update is downloaded: the toolbar shows Restart to Update. */
  updateReady: boolean;
  onAdd: () => void;
  onRestart: () => void;
}) {
  const total = organizations.reduce((n, o) => n + o.connections.length, 0);
  const on = organizations.reduce((n, o) => n + connectionsOn(o), 0);
  return (
    <>
      <Toolbar
        title="Overview"
        subtitle={total > 0 ? `${on} of ${total} connections on` : undefined}
      >
        {updateReady && (
          <ToolGroup>
            <ToolButton text="Restart to Update" onClick={onRestart} />
          </ToolGroup>
        )}
        <ToolGroup>
          <ToolButton label="Add organization" icon={<PlusIcon />} onClick={onAdd} />
        </ToolGroup>
      </Toolbar>
      {organizations.length === 0 ? (
        <main className="empty">
          <h2 className="empty-title">No organizations yet</h2>
          <p className="empty-detail">Organizations you add appear here.</p>
        </main>
      ) : (
        <main className="page">
          {organizations.map((organization) => (
            <section key={organization.id} aria-label={organization.name}>
              <div className="group-heading">
                <h2>{organization.name}</h2>
                <span className="secondary">{sessionText(organization)}</span>
              </div>
              <ul className="group">
                {organization.connections.map((connection) => {
                  const status = connectionStatus(organization, connection);
                  return (
                    <li key={connection.id} className="row">
                      <span className="connection-name">{connection.name}</span>
                      {status ? (
                        <span className="status" title={status}>
                          {status}
                        </span>
                      ) : (
                        <span
                          aria-hidden="true"
                          className={connection.state === "on" ? "line line-on" : "line"}
                        />
                      )}
                      <span className="service-count">
                        {serviceCount(connection.services.length)}
                      </span>
                      <span className="control">
                        <ConnectionControl organization={organization} connection={connection} />
                      </span>
                    </li>
                  );
                })}
              </ul>
              {organization.signInError && (
                <p className="note problem" role="alert">
                  Sign-in failed. {organization.signInError}
                </p>
              )}
            </section>
          ))}
        </main>
      )}
    </>
  );
}
