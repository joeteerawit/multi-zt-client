import { describe, expect, test } from "vitest";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { App } from "../app/App";
import type { Imported } from "../app/backend";
import { fakeApp, view } from "../test/backend";
import { group, sheet } from "../test/screen";
import type { OrganizationDraft } from "../organization";

const profile: OrganizationDraft = {
  name: "Globex",
  connections: [
    {
      name: "Nonprod",
      hostname: "connect.globex.example",
      localPort: 42001,
      addressPatterns: ["*.internal.globex.example"],
      services: [
        { kind: "webApp", name: "Grafana", url: "https://grafana.internal.globex.example" },
      ],
    },
    {
      name: "Prod",
      hostname: "connect-prod.globex.example",
      localPort: 42002,
      addressPatterns: ["*.prod.globex.example"],
      services: [
        {
          kind: "database",
          name: "Orders",
          host: "orders.prod.globex.example",
          port: 5432,
          localPort: 15432,
        },
      ],
    },
  ],
};

async function importWith(imported: Imported | null) {
  const app = fakeApp(view(), {
    import_profile: () => imported,
    add_organization: () => "o-globex",
  });
  const user = userEvent.setup();
  render(<App />);
  await user.click(await screen.findByRole("button", { name: "Add organization" }));
  const dialog = sheet("Add Organization");
  await waitFor(() =>
    expect(within(dialog).getByLabelText("Local port")).toHaveProperty("value", "41002"),
  );
  await user.click(within(dialog).getByRole("button", { name: "Import from File…" }));
  expect(app.sent("import_profile")).toEqual([{}]);
  return { app, user, dialog };
}

describe("Import a Profile", () => {
  test("fills in the sheet; the other connections and every service are kept", async () => {
    const { app, user, dialog } = await importWith({ organization: profile, replaces: null, problems: [] });
    await waitFor(() =>
      expect(group("Organization", dialog).getByLabelText("Name")).toHaveProperty("value", "Globex"),
    );
    const first = group("First Connection", dialog);
    expect(first.getByLabelText("Hostname")).toHaveProperty("value", "connect.globex.example");
    expect(first.getByLabelText("Local port")).toHaveProperty("value", "42001");
    expect(within(dialog).getByText("The profile also adds Prod. Its 2 services are kept.")).toBeTruthy();

    // The fields stay editable.
    const name = first.getByLabelText("Name");
    await user.clear(name);
    await user.type(name, "Nonprod EU");
    await user.click(within(dialog).getByRole("button", { name: "Add and Sign In" }));
    expect(app.sent("add_organization")).toEqual([
      {
        organization: {
          ...profile,
          connections: [{ ...profile.connections[0], name: "Nonprod EU" }, profile.connections[1]],
        },
      },
    ]);
  });

  test("problems of the Profile show under their fields", async () => {
    const { dialog } = await importWith({
      organization: profile,
      replaces: null,
      problems: [
        { field: "hostname", message: "connect.globex.example is already in Acme." },
        { field: "services", message: "Grafana: the address must be https." },
      ],
    });
    const first = group("First Connection", dialog);
    await waitFor(() => expect(first.getAllByRole("alert")).toHaveLength(2));
    expect(first.getAllByRole("alert").map((alert) => alert.textContent)).toEqual([
      "connect.globex.example is already in Acme.",
      "Grafana: the address must be https.",
    ]);
    expect(first.getByLabelText("Hostname").getAttribute("aria-invalid")).toBe("true");
  });

  test("a file that is not a Profile is explained, and the sheet stays as it was", async () => {
    const { dialog } = await importWith({
      organization: null,
      replaces: null,
      problems: [{ field: "profile", message: "This file is not a profile: unknown field `tunnel`." }],
    });
    expect((await within(dialog).findByRole("alert")).textContent).toBe(
      "This file is not a profile: unknown field `tunnel`.",
    );
    expect(group("Organization", dialog).getByLabelText("Name")).toHaveProperty("value", "");
    expect(group("First Connection", dialog).getByLabelText("Local port")).toHaveProperty("value", "41002");
  });

  test("a cancelled file dialog changes nothing", async () => {
    const { app, dialog } = await importWith(null);
    expect(group("Organization", dialog).getByLabelText("Name")).toHaveProperty("value", "");
    expect(within(dialog).queryByRole("alert")).toBeNull();
    expect(app.changes().map((call) => call.command)).toEqual(["import_profile"]);
  });

  test("a Profile of an Organization that is here replaces it, once the person says so", async () => {
    const { app, user } = await importWith({ organization: profile, replaces: "o-1", problems: [] });
    const dialog = await waitFor(() => sheet("Update Globex?"));
    expect(app.sent("replace_organization")).toEqual([]);
    await user.click(within(dialog).getByRole("button", { name: "Update" }));
    expect(app.sent("replace_organization")).toEqual([
      { organizationId: "o-1", organization: profile },
    ]);
    expect(app.sent("add_organization")).toEqual([]);
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  test("a replacement with a problem says why and cannot be saved", async () => {
    await importWith({
      organization: profile,
      replaces: "o-1",
      problems: [{ field: "localPort", message: "Port 42001 is used by Acme, Nonprod." }],
    });
    const dialog = await waitFor(() => sheet("Update Globex?"));
    expect(within(dialog).getByRole("alert").textContent).toBe("Port 42001 is used by Acme, Nonprod.");
    expect(within(dialog).getByRole("button", { name: "Update" })).toHaveProperty("disabled", true);
  });
});
