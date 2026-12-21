import { describe, expect, test } from "vitest";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { App } from "./App";
import { connection, fakeApp, organization, refusal, view } from "../test/backend";
import { group, sheet } from "../test/screen";

describe("Refusals from the app", () => {
  test("problems without a message are reported together at the top", async () => {
    fakeApp(view({ organizations: [organization()] }), {
      set_connection_on: () => {
        throw refusal([
          { field: "localPort", message: "Port 41001 is in use." },
          { field: "hostname", message: "connect.acme.example is not a hostname." },
        ]);
      },
    });
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole("switch", { name: "Acme, Nonprod" }));
    expect((await screen.findByRole("alert")).textContent).toContain(
      "Port 41001 is in use. connect.acme.example is not a hostname.",
    );
  });

  test("an error that is not a refusal is still shown as text", async () => {
    fakeApp(view({ organizations: [organization()] }), {
      set_connection_on: () => {
        throw "Command set_connection_on not allowed by ACL";
      },
    });
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole("switch", { name: "Acme, Nonprod" }));
    expect((await screen.findByRole("alert")).textContent).toContain(
      "Command set_connection_on not allowed by ACL",
    );
  });

  test("a storage problem stays at the top", async () => {
    fakeApp(view({ storageProblem: "organizations.json cannot be read; it was kept as it is." }));
    render(<App />);
    expect((await screen.findByRole("alert")).textContent).toBe(
      "organizations.json cannot be read; it was kept as it is.",
    );
  });
});

describe("view events", () => {
  test("a new View changes the screen", async () => {
    const app = fakeApp(view());
    const user = userEvent.setup();
    render(<App />);
    await screen.findByRole("heading", { name: "No organizations yet" });

    await app.send(view({ organizations: [organization()] }));
    expect(screen.queryByRole("heading", { name: "No organizations yet" })).toBeNull();
    await user.click(screen.getByRole("button", { name: /^Acme/ }));
    expect(screen.getByRole("heading", { level: 1, name: "Acme" })).toBeTruthy();

    await app.send(
      view({ organizations: [organization({ connections: [connection({ state: "connecting", on: true })] })] }),
    );
    expect(screen.getByText("Connecting…")).toBeTruthy();
    expect(screen.getByRole("switch", { name: "Acme, Nonprod" }).getAttribute("aria-checked")).toBe("true");
  });

  test("a removed organization falls back to the Overview", async () => {
    const app = fakeApp(view({ organizations: [organization()] }));
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole("button", { name: /^Acme/ }));
    await app.send(view());
    expect(screen.getByRole("heading", { level: 1, name: "Overview" })).toBeTruthy();
  });
});

describe("Keyboard in sheets", () => {
  async function openAdd() {
    fakeApp(view());
    const user = userEvent.setup();
    render(<App />);
    const opener = await screen.findByRole("button", { name: "Add organization" });
    await user.click(opener);
    const dialog = sheet("Add Organization");
    await waitFor(() =>
      expect(within(dialog).getByLabelText("Local port")).toHaveProperty("value", "41002"),
    );
    return { user, opener, dialog };
  }

  test("the first field has the focus; Escape cancels and gives the focus back", async () => {
    const { user, opener, dialog } = await openAdd();
    expect(document.activeElement).toBe(group("Organization", dialog).getByLabelText("Name"));
    await user.keyboard("Acme{Escape}");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(document.activeElement).toBe(opener);
  });

  test("Tab stays inside the sheet, both ways", async () => {
    const { user, dialog } = await openAdd();
    const first = group("Organization", dialog).getByLabelText("Name");
    // Fill it in, so the default button is enabled and is the last one.
    await user.keyboard("Acme");
    await user.type(group("First Connection", dialog).getByLabelText("Name"), "Nonprod");
    await user.type(group("First Connection", dialog).getByLabelText("Hostname"), "c.acme.example");
    const last = within(dialog).getByRole("button", { name: "Add and Sign In" });

    last.focus();
    await user.tab();
    expect(document.activeElement).toBe(first);
    await user.tab({ shift: true });
    expect(document.activeElement).toBe(last);
    for (let i = 0; i < 12; i++) {
      await user.tab();
      expect(dialog.contains(document.activeElement)).toBe(true);
    }
  });

  test("Return in a field submits; it does nothing while required fields are empty", async () => {
    const app = fakeApp(view(), { add_organization: () => "o-acme" });
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole("button", { name: "Add organization" }));
    const dialog = sheet("Add Organization");
    await waitFor(() =>
      expect(within(dialog).getByLabelText("Local port")).toHaveProperty("value", "41002"),
    );
    await user.keyboard("Acme{Enter}");
    expect(app.sent("add_organization")).toEqual([]);
    await user.type(group("First Connection", dialog).getByLabelText("Name"), "Nonprod");
    await user.type(group("First Connection", dialog).getByLabelText("Hostname"), "c.acme.example{Enter}");
    expect(app.sent("add_organization")).toHaveLength(1);
  });

  test("Escape on a confirmation goes back to the sheet it came from", async () => {
    const app = fakeApp(view({ organizations: [organization()] }));
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole("button", { name: /^Acme/ }));
    await user.click(screen.getByRole("button", { name: "Edit organization" }));
    await user.click(within(sheet("Edit Organization")).getByRole("button", { name: "Remove Organization…" }));
    expect(sheet("Remove Acme?")).toBeTruthy();
    await user.keyboard("{Escape}");
    expect(sheet("Edit Organization")).toBeTruthy();
    expect(app.changes()).toEqual([]);
  });
});
