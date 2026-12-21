import { afterEach } from "vitest";
import { cleanup } from "@testing-library/react";
import { clearMocks } from "@tauri-apps/api/mocks";

// Vitest has no global afterEach here, so Testing Library cannot clean up by itself.
afterEach(async () => {
  cleanup();
  // Unmounting stops the event listeners in promise callbacks; let them run before the
  // mocks they call are gone.
  await new Promise((resolve) => setTimeout(resolve));
  clearMocks();
});
