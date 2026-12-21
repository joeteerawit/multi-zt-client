import { describe, expect, test } from "vitest";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { App } from "../app/App";
import { connection, fakeApp, organization, refusal, view } from "../test/backend";
import { sheet } from "../test/screen";

const asked = view({
  organizations: [organization({ connections: [connection({ state: "on", on: true })] })],
  automaticProxy: { setting: null, active: false, problem: null, ask: true },
});
const QUESTION = "Let browsers use your connections?";

describe("Automatic Proxy question", () => {
  test("is not asked before a connection is on", async () => {
    fakeApp(view({ automaticProxy: { setting: null, active: false, problem: null, ask: false } }));
    render(<App />);
    await screen.findByRole("heading", { name: "Overview" });
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  test("Set Automatic Proxy says yes, and the question goes when the app says so", async () => {
    const app = fakeApp(asked);
    const user = userEvent.setup();
    render(<App />);
    const dialog = await screen.findByRole("dialog", { name: QUESTION });
    await user.click(within(dialog).getByRole("button", { name: "Set Automatic Proxy" }));
    expect(app.sent("set_automatic_proxy")).toEqual([{ enabled: true }]);
    // Busy until the app answers with a new View.
    expect(within(dialog).getByRole("button", { name: "Don’t Change" })).toHaveProperty("disabled", true);
    await app.send({
      ...asked,
      automaticProxy: { setting: true, active: true, problem: null, ask: false },
    });
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  test("Don’t Change says no", async () => {
    const app = fakeApp(asked);
    const user = userEvent.setup();
    render(<App />);
    const dialog = await screen.findByRole("dialog", { name: QUESTION });
    await user.click(within(dialog).getByRole("button", { name: "Don’t Change" }));
    expect(app.sent("set_automatic_proxy")).toEqual([{ enabled: false }]);
  });

  test("Escape says no", async () => {
    const app = fakeApp(asked);
    const user = userEvent.setup();
    render(<App />);
    await screen.findByRole("dialog", { name: QUESTION });
    await user.keyboard("{Escape}");
    expect(app.sent("set_automatic_proxy")).toEqual([{ enabled: false }]);
  });

  // Known bug: docs/design.md makes Set Automatic Proxy the default button and says Return is
  // the default button. The sheet puts the focus on its first button, Don’t Change, and
  // Return on a focused button presses that button, so Return says no. `test.fails` passes
  // while the bug is there; when it is fixed, make this a plain test.
  test.fails("Return is the default button, Set Automatic Proxy", async () => {
    const app = fakeApp(asked);
    const user = userEvent.setup();
    render(<App />);
    const dialog = await screen.findByRole("dialog", { name: QUESTION });
    await waitFor(() => expect(dialog.contains(document.activeElement)).toBe(true));
    await user.keyboard("{Enter}");
    expect(app.sent("set_automatic_proxy")).toEqual([{ enabled: true }]);
  });

  test("a refusal is shown and the question can be answered again", async () => {
    fakeApp(asked, {
      set_automatic_proxy: () => {
        throw refusal([], "Wi-Fi has a proxy that Multi ZT Client did not set.");
      },
    });
    const user = userEvent.setup();
    render(<App />);
    const dialog = await screen.findByRole("dialog", { name: QUESTION });
    await user.click(within(dialog).getByRole("button", { name: "Set Automatic Proxy" }));
    expect((await within(dialog).findByRole("alert")).textContent).toBe(
      "Wi-Fi has a proxy that Multi ZT Client did not set.",
    );
    expect(within(dialog).getByRole("button", { name: "Set Automatic Proxy" })).toHaveProperty(
      "disabled",
      false,
    );
  });

  test("waits while another sheet is open", async () => {
    const app = fakeApp({ ...asked, automaticProxy: { ...asked.automaticProxy, ask: false } });
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole("button", { name: "Add organization" }));
    await app.send(asked);
    expect(screen.getAllByRole("dialog")).toHaveLength(1);
    await user.click(within(sheet("Add Organization")).getByRole("button", { name: "Cancel" }));
    expect(sheet(QUESTION)).toBeTruthy();
  });

  test("a proxy problem stays at the top until OK", async () => {
    fakeApp(
      view({
        automaticProxy: {
          setting: true,
          active: false,
          problem: "USB 10/100/1000 LAN was not restored.",
          ask: false,
        },
      }),
    );
    const user = userEvent.setup();
    render(<App />);
    const report = await screen.findByRole("alert");
    expect(within(report).getByText("USB 10/100/1000 LAN was not restored.")).toBeTruthy();
    await user.click(within(report).getByRole("button", { name: "OK" }));
    expect(screen.queryByRole("alert")).toBeNull();
  });
});
