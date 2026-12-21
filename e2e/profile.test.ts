/**
 * Import from File… opens the macOS file dialog (NSOpenPanel) from the app's Rust side. A
 * WebDriver server in the webview cannot reach it; driving it would take Accessibility
 * permission or keystrokes to the real screen. A debug-only path that skips the dialog would
 * test a different way in than the person's, so this is not covered here. The window tests
 * (src/profile/profile.test.tsx) cover the sheet with the command's answers, and the Rust tests
 * cover reading and checking the file.
 */
import { test } from "node:test";

test.skip("Import from File… fills in the Add Organization sheet (the file dialog cannot be driven honestly)");
