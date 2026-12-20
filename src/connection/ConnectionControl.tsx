import type { Connection } from ".";
import { stateText, switchedOn } from ".";
import { backend } from "../app/backend";
import { useRun } from "../app/report";
import type { Organization } from "../organization";
import { Switch } from "./Switch";

function signingInThrough(organization: Organization, connection: Connection): boolean {
  return organization.signInConnectionId === connection.id;
}

/** The secondary text for a Connection that is neither plainly on nor off. */
export function connectionStatus(organization: Organization, connection: Connection): string | null {
  if (signingInThrough(organization, connection)) {
    return organization.signInLinkOpened ? "Finish signing in in your browser." : "Signing in…";
  }
  if (organization.session === "active" && connection.needsSignIn) {
    return "Needs its own sign-in";
  }
  const text = stateText(connection.state);
  if (!text) return null;
  return connection.reason ? `${text}: ${connection.reason}` : text;
}

/**
 * What the person can do with a Connection: its switch while the Session is active, Sign In
 * when it needs one, Cancel during its sign-in, Retry after it failed. Nothing otherwise.
 */
export function ConnectionControl({
  organization,
  connection,
}: {
  organization: Organization;
  connection: Connection;
}) {
  const run = useRun();
  const label = `${organization.name}, ${connection.name}`;

  if (signingInThrough(organization, connection)) {
    return (
      <button
        type="button"
        className="push"
        aria-label={`Cancel the sign-in to ${organization.name}`}
        onClick={() => run(() => backend.cancelSignIn(organization.id))}
      >
        Cancel
      </button>
    );
  }
  const signIn = (
    <button
      type="button"
      className="push"
      aria-label={`Sign in to ${label}`}
      onClick={() => run(() => backend.signIn(organization.id, connection.id))}
    >
      Sign In…
    </button>
  );
  switch (organization.session) {
    case "signedOut":
    case "ended":
      return signIn;
    case "signingIn":
      return null;
    case "active":
      if (connection.needsSignIn) return signIn;
      if (connection.state === "failed") {
        return (
          <button
            type="button"
            className="push"
            aria-label={`Retry ${label}`}
            onClick={() => run(() => backend.setConnectionOn(connection.id, true))}
          >
            Retry
          </button>
        );
      }
      return (
        <Switch
          checked={switchedOn(connection.state)}
          label={label}
          onChange={(on) => run(() => backend.setConnectionOn(connection.id, on))}
        />
      );
  }
}
