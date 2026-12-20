import type { Connection } from "../connection";
import type { Organization } from "../organization";

/**
 * The importable file describing an Organization, its Connections and Services, without
 * secrets. The Session and the Connection state are runtime state, so a Profile has neither.
 */
export interface Profile {
  version: 1;
  organization: Omit<Organization, "session" | "connections"> & {
    connections: Omit<Connection, "state">[];
  };
}
