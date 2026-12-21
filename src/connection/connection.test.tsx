import { describe, expect, test } from "vitest";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { App } from "../app/App";
import { connection, fakeApp, organization, refusal, view } from "../test/backend";
import { group, sheet } from "../test/screen";
import type { Service } from "../service";

const orders: Service = {
  kind: "database",
  name: "Orders database",
  host: "orders-db.internal.acme.example",
  port: 5432,
  localPort: 15432,
};

const saved = view({
  organizations: [
    organization({
      connections: [
        connection({ services: [orders], serviceProblems: [null] }),
        connection({
          id: "c-prod",
          name: "Prod",
          hostname: "connect-prod.acme.example",
          localPort: 41003,
          addressPatterns: ["*.prod.acme.example"],
        }),
      ],
    }),
  ],
});

async function openOrganization() {
  const user = userEvent.setup();
  render(<App />);
  await user.click(await screen.findByRole("button", { name: /^Acme/ }));
  return user;
}

describe("Add Connection", () => {
  test("needs a name and a hostname, then sends what was typed", async () => {
    const app = fakeApp(saved, { add_connection: () => "c-staging" });
    const user = await openOrganization();
    await user.click(screen.getByRole("button", { name: "Add connection" }));
    const dialog = sheet("Add Connection to Acme");
    await waitFor(() =>
      expect(within(dialog).getByLabelText("Local port")).toHaveProperty("value", "41002"),
    );
    const add = within(dialog).getByRole("button", { name: "Add" });
    expect(add).toHaveProperty("disabled", true);

    await user.type(within(dialog).getByLabelText("Name"), "Staging");
    expect(add).toHaveProperty("disabled", true);
    await user.type(within(dialog).getByLabelText("Hostname"), "connect-staging.acme.example");
    await user.type(within(dialog).getByRole("textbox", { name: /^Addresses/ }), "*.staging.acme.example");
    expect(add).toHaveProperty("disabled", false);
    await user.click(add);

    expect(app.sent("add_connection")).toEqual([
      {
        organizationId: "o-acme",
        connection: {
          name: "Staging",
          hostname: "connect-staging.acme.example",
          localPort: 41002,
          addressPatterns: ["*.staging.acme.example"],
          services: [],
        },
      },
    ]);
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  test("a port in use is shown under the connection's fields", async () => {
    fakeApp(saved, {
      add_connection: () => {
        throw refusal([{ field: "localPort", message: "Port 41002 is in use by another app." }]);
      },
    });
    const user = await openOrganization();
    await user.click(screen.getByRole("button", { name: "Add connection" }));
    const dialog = sheet("Add Connection to Acme");
    await waitFor(() =>
      expect(within(dialog).getByLabelText("Local port")).toHaveProperty("value", "41002"),
    );
    await user.type(within(dialog).getByLabelText("Name"), "Staging");
    await user.type(within(dialog).getByLabelText("Hostname"), "connect-staging.acme.example");
    await user.click(within(dialog).getByRole("button", { name: "Add" }));

    const fields = group("Connection", dialog);
    expect((await fields.findByRole("alert")).textContent).toBe("Port 41002 is in use by another app.");
    expect(fields.getByLabelText("Local port").getAttribute("aria-invalid")).toBe("true");
    expect(group("Addresses", dialog).queryByRole("alert")).toBeNull();
  });

  test("a port typed before the suggestion arrives is kept", async () => {
    let suggest: (port: number) => void = () => {};
    fakeApp(saved, { suggest_port: () => new Promise<number>((resolve) => (suggest = resolve)) });
    const user = await openOrganization();
    await user.click(screen.getByRole("button", { name: "Add connection" }));
    const dialog = sheet("Add Connection to Acme");
    await user.type(within(dialog).getByLabelText("Local port"), "42000");
    await act(async () => suggest(41002));
    expect(within(dialog).getByLabelText("Local port")).toHaveProperty("value", "42000");
  });

  test("Cancel changes nothing", async () => {
    const app = fakeApp(saved);
    const user = await openOrganization();
    await user.click(screen.getByRole("button", { name: "Add connection" }));
    const dialog = sheet("Add Connection to Acme");
    await user.type(within(dialog).getByLabelText("Name"), "Staging");
    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(app.changes()).toEqual([]);
  });
});

describe("Edit Connection", () => {
  test("shows the saved values and keeps the ones not changed, Services included", async () => {
    const app = fakeApp(saved);
    const user = await openOrganization();
    await user.click(screen.getByRole("button", { name: "Edit Nonprod" }));
    const dialog = sheet("Edit Connection");
    expect(within(dialog).getByLabelText("Hostname")).toHaveProperty("value", "connect.acme.example");
    expect(within(dialog).getByLabelText("Local port")).toHaveProperty("value", "41001");
    expect(within(dialog).getByText("1 service kept as they are.")).toBeTruthy();

    const name = within(dialog).getByLabelText("Name");
    await user.clear(name);
    await user.type(name, "Nonprod EU");
    await user.click(within(dialog).getByRole("button", { name: "Save" }));

    expect(app.sent("update_connection")).toEqual([
      {
        organizationId: "o-acme",
        connectionId: "c-nonprod",
        connection: {
          name: "Nonprod EU",
          hostname: "connect.acme.example",
          localPort: 41001,
          addressPatterns: ["*.internal.acme.example"],
          services: [orders],
        },
      },
    ]);
    // It never asked for a new port.
    expect(app.sent("suggest_port")).toEqual([]);
  });

  test("Remove asks first, then removes the connection", async () => {
    const app = fakeApp(saved);
    const user = await openOrganization();
    await user.click(screen.getByRole("button", { name: "Edit Prod" }));
    await user.click(within(sheet("Edit Connection")).getByRole("button", { name: "Remove Connection…" }));
    const confirm = sheet("Remove Prod?");
    expect(within(confirm).getByText(/Prod is turned off and removed from Acme/)).toBeTruthy();
    await user.click(within(confirm).getByRole("button", { name: "Cancel" }));
    expect(app.changes()).toEqual([]);

    await user.click(within(sheet("Edit Connection")).getByRole("button", { name: "Remove Connection…" }));
    await user.click(within(sheet("Remove Prod?")).getByRole("button", { name: "Remove" }));
    expect(app.sent("remove_connection")).toEqual([
      { organizationId: "o-acme", connectionId: "c-prod" },
    ]);
  });

  test("the last connection of an organization cannot be removed", async () => {
    fakeApp(view({ organizations: [organization()] }));
    const user = await openOrganization();
    await user.click(screen.getByRole("button", { name: "Edit Nonprod" }));
    expect(
      within(sheet("Edit Connection")).queryByRole("button", { name: "Remove Connection…" }),
    ).toBeNull();
  });

  test("Cancel changes nothing", async () => {
    const app = fakeApp(saved);
    const user = await openOrganization();
    await user.click(screen.getByRole("button", { name: "Edit Nonprod" }));
    const dialog = sheet("Edit Connection");
    await user.type(within(dialog).getByLabelText("Hostname"), "x");
    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(app.changes()).toEqual([]);
    await user.click(screen.getByRole("button", { name: "Edit Nonprod" }));
    expect(within(sheet("Edit Connection")).getByLabelText("Hostname")).toHaveProperty(
      "value",
      "connect.acme.example",
    );
  });
});
