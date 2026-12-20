import type { Service } from "../service";
import type { AddressPattern } from "./addressPattern";

export type { AddressPattern } from "./addressPattern";

/**
 * A named way into an Organization, for example Nonprod. Has a hostname, a local port,
 * Address Patterns, Services, and a state.
 */
export interface Connection {
  name: string;
  hostname: string;
  localPort: number;
  addressPatterns: AddressPattern[];
  services: Service[];
  state: ConnectionState;
}

/** The state of a Connection. */
export type ConnectionState = "off" | "connecting" | "on" | "reconnecting" | "failed" | "portInUse";
