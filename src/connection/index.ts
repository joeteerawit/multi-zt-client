import type { Service } from "../service";
import type { AddressPattern } from "./addressPattern";

export type { AddressPattern } from "./addressPattern";

/** A Connection as the person types it in a sheet or a Profile describes it. */
export interface ConnectionDraft {
  name: string;
  hostname: string;
  localPort: number;
  addressPatterns: AddressPattern[];
  services: Service[];
}

/**
 * A named way into an Organization, for example Nonprod. Has a hostname, a local port,
 * Address Patterns, Services, and a state. `on` is the person's switch.
 */
export interface Connection extends ConnectionDraft {
  id: string;
  /** What is wrong with each Service, by index, or `null`. */
  serviceProblems: (string | null)[];
  on: boolean;
  state: ConnectionState;
  /** Why it failed or why its port is taken. */
  reason: string | null;
  /** The Session is active but this Connection needs its own Sign In. */
  needsSignIn: boolean;
}

/** The state of a Connection. */
export type ConnectionState = "off" | "connecting" | "on" | "reconnecting" | "failed" | "portInUse";

/** The switch is on while the Connection is on or on its way (docs/design.md). */
export function switchedOn(state: ConnectionState): boolean {
  return state === "connecting" || state === "on" || state === "reconnecting";
}

/** The secondary text for a state that has one. */
export function stateText(state: ConnectionState): string | null {
  switch (state) {
    case "connecting":
      return "Connecting…";
    case "reconnecting":
      return "Reconnecting…";
    case "failed":
      return "Failed";
    case "portInUse":
      return "Port in use";
    default:
      return null;
  }
}
