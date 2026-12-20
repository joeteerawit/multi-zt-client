import type { Connection } from "../connection";
import type { Session } from "./session";

export type { Session } from "./session";

/** A Zero Trust organization the person signs in to. Has a name and one or more Connections. */
export interface Organization {
  name: string;
  session: Session;
  connections: Connection[];
}
