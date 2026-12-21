/**
 * The macOS setting that points browsers at a proxy auto-config file. While a Connection is
 * on, and the person said yes, the app sets it to its own file (ADR 0003).
 */
export interface AutomaticProxy {
  /** The person's answer; `null` until they gave one. */
  setting: boolean | null;
  /** The Mac points at the app's file now. */
  active: boolean;
  /** Why it is not set, or what was not restored. */
  problem: string | null;
  /** No answer yet and a Connection is on: the window asks. */
  ask: boolean;
}
