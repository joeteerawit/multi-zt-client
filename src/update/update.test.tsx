import { describe, expect, test } from "vitest";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { App } from "../app/App";
import { fakeApp, refusal, update, view } from "../test/backend";
import { sheet } from "../test/screen";

const ready = view({
  update: update({ activity: "ready", ready: { version: "0.2.0", notes: "Faster sign-in." } }),
});

async function openSettings() {
  const user = userEvent.setup();
  render(<App />);
  await user.click(await screen.findByRole("button", { name: "Settings" }));
  return { user, updates: within(await screen.findByRole("region", { name: "Updates" })) };
}

describe("Update notice and sheet", () => {
  test("the Overview offers Restart to Update; the sheet shows the version and its notes", async () => {
    const app = fakeApp(ready);
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole("button", { name: "Restart to Update" }));
    const dialog = sheet("Update to version 0.2.0");
    expect(within(dialog).getByRole("heading", { name: "What’s new" })).toBeTruthy();
    expect(within(dialog).getByText("Faster sign-in.")).toBeTruthy();
    expect(app.changes()).toEqual([]);
  });

  test("Later closes it and installs nothing; so does Escape", async () => {
    const app = fakeApp(ready);
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole("button", { name: "Restart to Update" }));
    await user.click(within(sheet("Update to version 0.2.0")).getByRole("button", { name: "Later" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    await user.click(screen.getByRole("button", { name: "Restart to Update" }));
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(app.changes()).toEqual([]);
  });

  test("Restart to Update installs; while it does, the sheet says so and cannot be left", async () => {
    let finish: () => void = () => {};
    const app = fakeApp(ready, {
      restart_to_update: () => new Promise<void>((resolve) => (finish = resolve)),
    });
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole("button", { name: "Restart to Update" }));
    const dialog = sheet("Update to version 0.2.0");
    await user.click(within(dialog).getByRole("button", { name: "Restart to Update" }));
    expect(app.sent("restart_to_update")).toEqual([{}]);
    expect(within(dialog).getByRole("status").textContent).toBe("Installing…");
    expect(within(dialog).getByRole("button", { name: "Later" })).toHaveProperty("disabled", true);
    await user.keyboard("{Escape}");
    expect(sheet("Update to version 0.2.0")).toBeTruthy();
    finish();
  });

  // Known bug, as in the Automatic Proxy question: the focus starts on Later, so Return
  // presses Later instead of the default button (docs/design.md). Plain test once fixed.
  test.fails("Return is the default button, Restart to Update", async () => {
    const app = fakeApp(ready);
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole("button", { name: "Restart to Update" }));
    await user.keyboard("{Enter}");
    expect(app.sent("restart_to_update")).toEqual([{}]);
  });

  test("a failed install says why, and the app keeps running", async () => {
    fakeApp(ready, {
      restart_to_update: () => {
        throw refusal([], "The update could not be installed: the disk is full.");
      },
    });
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole("button", { name: "Restart to Update" }));
    const dialog = sheet("Update to version 0.2.0");
    await user.click(within(dialog).getByRole("button", { name: "Restart to Update" }));
    expect((await within(dialog).findByRole("alert")).textContent).toBe(
      "The update could not be installed: the disk is full.",
    );
    expect(within(dialog).getByRole("button", { name: "Later" })).toHaveProperty("disabled", false);
  });

  test("the menu bar's Restart to Update opens the sheet in the window", async () => {
    const app = fakeApp(ready);
    render(<App />);
    await screen.findByRole("heading", { name: "Overview" });
    await app.sendEvent("review-update");
    expect(sheet("Update to version 0.2.0")).toBeTruthy();
  });

  test("the sheet goes if the update is gone meanwhile", async () => {
    const app = fakeApp(ready);
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole("button", { name: "Restart to Update" }));
    await app.send(view());
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  test("a copy that cannot update itself asks to be moved, until OK", async () => {
    fakeApp(
      view({
        update: update({
          misplaced: true,
          blocked: "Move Multi ZT Client to the Applications folder to get updates.",
        }),
      }),
    );
    const user = userEvent.setup();
    render(<App />);
    const notice = await screen.findByRole("status");
    expect(notice.textContent).toContain("Move Multi ZT Client to the Applications folder");
    await user.click(within(notice).getByRole("button", { name: "OK" }));
    expect(screen.queryByText(/Move Multi ZT Client/)).toBeNull();
  });
});

describe("Updates in Settings", () => {
  test("Check Now and the automatic check", async () => {
    const app = fakeApp(view());
    const { user, updates } = await openSettings();
    expect(updates.getByRole("status").textContent).toBe(
      "The first check runs shortly after the app starts.",
    );
    await user.click(updates.getByRole("button", { name: "Check Now" }));
    expect(app.sent("check_for_updates")).toEqual([{}]);
    await user.click(updates.getByRole("switch", { name: "Check for updates automatically" }));
    expect(app.sent("set_automatic_update_check")).toEqual([{ enabled: false }]);
  });

  test("while checking, Check Now waits", async () => {
    fakeApp(view({ update: update({ activity: "checking" }) }));
    const { updates } = await openSettings();
    expect(updates.getByRole("status").textContent).toBe("Checking for updates…");
    expect(updates.getByRole("button", { name: "Check Now" })).toHaveProperty("disabled", true);
  });

  test("a failed check says what happened, in plain words", async () => {
    const at = Date.now() / 1000;
    fakeApp(
      view({
        update: update({
          result: { at, message: "The update’s signature is not valid, so it was not installed.", failed: true },
        }),
      }),
    );
    const { updates } = await openSettings();
    expect(updates.getByRole("status").textContent).toBe(
      "The update’s signature is not valid, so it was not installed.",
    );
    expect(updates.getByText(/^Today at /)).toBeTruthy();
    expect(updates.getByRole("button", { name: "Check Now" })).toHaveProperty("disabled", false);
  });

  test("a blocked copy cannot check", async () => {
    fakeApp(view({ update: update({ blocked: "This copy runs from a disk image." }) }));
    const { updates } = await openSettings();
    expect(updates.getByRole("status").textContent).toBe("This copy runs from a disk image.");
    expect(updates.getByRole("button", { name: "Check Now" })).toHaveProperty("disabled", true);
  });

  test("a ready update shows Restart to Update… instead of Check Now", async () => {
    fakeApp(ready);
    const { user, updates } = await openSettings();
    expect(updates.queryByRole("button", { name: "Check Now" })).toBeNull();
    await user.click(updates.getByRole("button", { name: "Restart to Update…" }));
    await waitFor(() => expect(sheet("Update to version 0.2.0")).toBeTruthy());
  });
});
