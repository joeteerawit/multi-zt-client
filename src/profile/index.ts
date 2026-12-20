import type { OrganizationDraft } from "../organization";

/**
 * The importable file describing an Organization, its Connections and Services, without
 * secrets. The app reads and checks it; the window only receives the result.
 */
export interface Profile {
  version: 1;
  organization: OrganizationDraft;
}
