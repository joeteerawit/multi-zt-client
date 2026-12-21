import { describe, expect, test } from "vitest";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { App } from "./App";
import { SETTINGS, fakeApp, refusal, view } from "../test/backend";

async function openSettings() {
  const user = userEvent.setup();
  render(<App />);
  await user.click(await screen.findByRole("button", { name: "Settings" }));
  await screen.findByRole("heading", { level: 1, name: "Settings" });
  return user;
}

describe("Settings", () => {
  test("shows the versions", async () => {
    fakeApp(view());
    await openSettings();
    const about = within(screen.getByRole("region", { name: "About" }));
    expect(await about.findByText("0.1.1")).toBeTruthy();
    expect(about.getByText("2026.12.2")).toBeTruthy();
  });

  test("Open at login turns on, and shows what the app says afterwards", async () => {
    let openAtLogin = false;
    const app = fakeApp(view(), {
      get_settings: () => ({ ...SETTINGS, openAtLogin }),
      set_open_at_login: ({ enabled }) => {
        openAtLogin = enabled as boolean;
      },
    });
    const user = await openSettings();
    const toggle = await screen.findByRole("switch", { name: "Open at login" });
    expect(toggle.getAttribute("aria-checked")).toBe("false");
    await user.click(toggle);
    expect(app.sent("set_open_at_login")).toEqual([{ enabled: true }]);
    await waitFor(() =>
      expect(screen.getByRole("switch", { name: "Open at login" }).getAttribute("aria-checked")).toBe(
        "true",
      ),
    );
  });

  test("a refused Open at login is reported", async () => {
    fakeApp(view(), {
      set_open_at_login: () => {
        throw refusal([], "Could not change Open at Login: no LaunchAgents folder.");
      },
    });
    const user = await openSettings();
    await user.click(await screen.findByRole("switch", { name: "Open at login" }));
    expect(
      within(await screen.findByRole("alert")).getByText(
        "Could not change Open at Login: no LaunchAgents folder.",
      ),
    ).toBeTruthy();
  });

  test("the Automatic Proxy switch shows the answer and changes it", async () => {
    const app = fakeApp(
      view({ automaticProxy: { setting: true, active: true, problem: null, ask: false } }),
    );
    const user = await openSettings();
    const general = within(screen.getByRole("region", { name: "General" }));
    const toggle = general.getByRole("switch", { name: "Set the Automatic Proxy" });
    expect(toggle.getAttribute("aria-checked")).toBe("true");
    expect(general.getByText("In use")).toBeTruthy();
    await user.click(toggle);
    expect(app.sent("set_automatic_proxy")).toEqual([{ enabled: false }]);

    await app.send(view({ automaticProxy: { setting: false, active: false, problem: null, ask: false } }));
    expect(toggle.getAttribute("aria-checked")).toBe("false");
    expect(general.queryByText("In use")).toBeNull();
    await user.click(toggle);
    expect(app.sent("set_automatic_proxy")[1]).toEqual({ enabled: true });
  });

  test("an answer not given yet shows the switch off; a problem is explained", async () => {
    fakeApp(
      view({
        automaticProxy: {
          setting: true,
          active: false,
          problem: "Wi-Fi has a proxy that Multi ZT Client did not set.",
          ask: false,
        },
      }),
    );
    await openSettings();
    const general = within(screen.getByRole("region", { name: "General" }));
    expect(general.getByText("Not in use")).toBeTruthy();
    expect(general.getByText("Wi-Fi has a proxy that Multi ZT Client did not set.")).toBeTruthy();
  });

  test("Show Logs asks the app to open the log folder", async () => {
    const app = fakeApp(view());
    const user = await openSettings();
    await user.click(screen.getByRole("button", { name: "Show Logs" }));
    expect(app.sent("show_logs")).toEqual([{}]);
  });
});
