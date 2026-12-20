import type { Connection, ConnectionDraft } from "../connection";
import { switchedOn } from "../connection";
import type { Session } from "./session";

export type { Session } from "./session";

/** An Organization as the person types it in the Add sheet or a Profile describes it. */
export interface OrganizationDraft {
  name: string;
  connections: ConnectionDraft[];
}

/** A Zero Trust organization the person signs in to. Has a name and one or more Connections. */
export interface Organization {
  id: string;
  name: string;
  session: Session;
  /** Seconds since 1970. */
  expiresAt: number | null;
  email: string | null;
  /** One sign-in covers every Connection. */
  organizationToken: boolean;
  signInConnectionId: string | null;
  signInLinkOpened: boolean;
  signInError: string | null;
  connections: Connection[];
}

export function connectionsOn(organization: Organization): number {
  return organization.connections.filter((c) => switchedOn(c.state)).length;
}

/** The status on the Organization's sidebar row: `1 of 2`, `On` or `Signed out`. */
export function sidebarStatus(organization: Organization): string {
  switch (organization.session) {
    case "signingIn":
      return "Signing in…";
    case "active": {
      const on = connectionsOn(organization);
      const all = organization.connections.length;
      return on === all ? "On" : `${on} of ${all}`;
    }
    default:
      return "Signed out";
  }
}

/** The line under an Organization's name: the email, or what the Session is doing. */
export function sessionText(organization: Organization): string {
  switch (organization.session) {
    case "active":
      return organization.email ?? "Signed in";
    case "signingIn":
      return "Signing in…";
    case "ended":
      return "Session ended";
    case "signedOut":
      return "Signed out";
  }
}

/** `18:30` today, `Mon 09:00` on another day. */
export function formatExpiry(seconds: number, now = new Date()): string {
  const date = new Date(seconds * 1000);
  const sameDay = date.toDateString() === now.toDateString();
  return new Intl.DateTimeFormat(undefined, {
    weekday: sameDay ? undefined : "short",
    hour: "2-digit",
    minute: "2-digit",
  }).format(date);
}
