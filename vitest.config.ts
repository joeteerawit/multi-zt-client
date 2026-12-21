import { defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";

// The window tests: the React window in jsdom, with Tauri's IPC mocks in place of the app.
export default defineConfig({
  plugins: [react()],
  test: {
    environment: "jsdom",
    include: ["src/**/*.test.{ts,tsx}"],
    setupFiles: ["src/test/setup.ts"],
    // Only with `npm test -- --coverage`. Files no test loads count too.
    coverage: {
      include: ["src/**/*.{ts,tsx}"],
      exclude: ["src/test/**", "src/**/*.test.{ts,tsx}"],
      reporter: ["text", "lcov"],
    },
  },
});
