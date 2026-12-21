/**
 * Updates: the app looks for a newer version once a day, downloads it in the background, and
 * installs it only when the person chooses Restart to Update (ADR 0005).
 */
export type UpdateActivity = "idle" | "checking" | "downloading" | "ready" | "installing";

export interface Update {
  /** The setting: check automatically. */
  automatic: boolean;
  activity: UpdateActivity;
  /** The downloaded update, while it waits for Restart to Update. */
  ready: { version: string; notes: string } | null;
  /** The last check, download or install, in plain words. */
  result: { at: number; message: string; failed: boolean } | null;
  /** Why this copy does not update itself. */
  blocked: string | null;
  /** It runs where it cannot replace itself: the window asks the person to move it. */
  misplaced: boolean;
}

/** What Settings says about updates now. */
export function updateText(update: Update): string {
  if (update.blocked) return update.blocked;
  switch (update.activity) {
    case "checking":
      return "Checking for updates…";
    case "downloading":
      return "Downloading the new version…";
    case "installing":
      return "Installing the new version…";
    default:
      if (update.result) return update.result.message;
      return update.automatic ? "The first check runs shortly after the app starts." : "Not checked yet.";
  }
}

/** When the last result came, for Settings: the time today, the date and time before. */
export function resultTime(at: number, now = new Date()): string {
  const when = new Date(at * 1000);
  const time = when.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  if (when.toDateString() === now.toDateString()) return `Today at ${time}`;
  return `${when.toLocaleDateString([], { dateStyle: "medium" })} at ${time}`;
}
