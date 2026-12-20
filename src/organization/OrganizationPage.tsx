import type { Organization } from ".";
import { formatExpiry } from ".";
import { backend } from "../app/backend";
import { useRun } from "../app/report";
import { ToolButton, ToolGroup, Toolbar } from "../app/Toolbar";
import { PencilIcon, PlusIcon } from "../app/icons";
import type { Connection } from "../connection";
import { ConnectionControl, connectionStatus } from "../connection/ConnectionControl";
import { serviceAddress, serviceKind } from "../service";

function subtitle(organization: Organization): string {
  switch (organization.session) {
    case "active": {
      const who = organization.email ? `Signed in as ${organization.email}` : "Signed in";
      return organization.expiresAt
        ? `${who}, until ${formatExpiry(organization.expiresAt)}`
        : who;
    }
    case "signingIn":
      return "Signing in…";
    case "ended":
      return "Session ended";
    case "signedOut":
      return "Signed out";
  }
}

/** One Organization: its Session, and each Connection with its Services. */
export function OrganizationPage({
  organization,
  onEdit,
  onAddConnection,
  onEditConnection,
}: {
  organization: Organization;
  onEdit: () => void;
  onAddConnection: () => void;
  onEditConnection: (connection: Connection) => void;
}) {
  const run = useRun();
  const id = organization.id;
  const session =
    organization.session === "active" ? (
      <ToolButton text="Sign Out" onClick={() => run(() => backend.signOut(id))} />
    ) : organization.session === "signingIn" ? (
      <ToolButton text="Cancel Sign-In" onClick={() => run(() => backend.cancelSignIn(id))} />
    ) : (
      <ToolButton text="Sign In…" onClick={() => run(() => backend.signIn(id))} />
    );

  return (
    <>
      <Toolbar title={organization.name} subtitle={subtitle(organization)}>
        <ToolGroup>{session}</ToolGroup>
        <ToolGroup>
          <ToolButton label="Edit organization" icon={<PencilIcon />} onClick={onEdit} />
          <ToolButton label="Add connection" icon={<PlusIcon />} onClick={onAddConnection} />
        </ToolGroup>
      </Toolbar>
      <main className="page">
        {organization.signInError && (
          <p className="note problem page-note" role="alert">
            Sign-in failed. {organization.signInError}
          </p>
        )}
        {organization.connections.map((connection) => {
          const status = connectionStatus(organization, connection);
          return (
            <section key={connection.id} aria-label={connection.name}>
              <div className="group-heading">
                <h2>{connection.name}</h2>
                <span className="heading-detail">
                  <span className="secondary">Local proxy 127.0.0.1:{connection.localPort}</span>
                  {status && (
                    <span className="secondary status-inline" title={status}>
                      {status}
                    </span>
                  )}
                </span>
                <button
                  type="button"
                  className="icon-button"
                  aria-label={`Edit ${connection.name}`}
                  title={`Edit ${connection.name}`}
                  onClick={() => onEditConnection(connection)}
                >
                  <PencilIcon />
                </button>
                <ConnectionControl organization={organization} connection={connection} />
              </div>
              <ul className="group">
                {connection.services.length === 0 && (
                  <li className="row">
                    <span className="secondary">No services</span>
                  </li>
                )}
                {connection.services.map((service) => (
                  <li key={`${service.kind}:${service.name}`} className="row">
                    <span className="service-name">{service.name}</span>
                    <span className="service-kind">{serviceKind(service)}</span>
                    <code className="address">{serviceAddress(service, connection.localPort)}</code>
                  </li>
                ))}
              </ul>
            </section>
          );
        })}
        {organization.session === "active" && !organization.organizationToken && (
          <p className="note page-note">
            {organization.name} gave a sign-in for one connection at a time, so each connection
            signs in on its own.
          </p>
        )}
      </main>
    </>
  );
}
