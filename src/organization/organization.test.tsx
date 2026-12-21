import { describe, expect, test } from "vitest";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { App } from "../app/App";
import { connection, fakeApp, organization, refusal, view } from "../test/backend";
import { group, sheet } from "../test/screen";

async function openAddSheet() {
  const user = userEvent.setup();
  render(<App />);
  await user.click(await screen.findByRole("button", { name: "Add organization" }));
  const dialog = sheet("Add Organization");
  // The suggested local port arrives from the app.
  await waitFor(() =>
    expect(within(dialog).getByLabelText("Local port")).toHaveProperty("value", "41002"),
  );
  return { user, dialog };
}

async function fillIn(user: ReturnType<typeof userEvent.setup>, dialog: HTMLElement) {
  await user.type(group("Organization", dialog).getByLabelText("Name"), "Acme");
  const first = group("First Connection", dialog);
  await user.type(first.getByLabelText("Name"), "Nonprod");
  await user.type(first.getByLabelText("Hostname"), "connect.acme.example");
  await user.type(
    within(dialog).getByRole("textbox", { name: "Addresses to send through this connection" }),
    "*.internal.acme.example{Enter}  grafana.acme.example  {Enter}{Enter}",
  );
}

describe("Add Organization", () => {
  test("starts empty and says so", async () => {
    fakeApp(view());
    render(<App />);
    expect(await screen.findByRole("heading", { name: "No organizations yet" })).toBeTruthy();
  });

  test("needs a name, a connection name and a hostname before it can add", async () => {
    fakeApp(view());
    const { user, dialog } = await openAddSheet();
    const add = within(dialog).getByRole("button", { name: "Add and Sign In" });
    expect(add).toHaveProperty("disabled", true);

    await user.type(group("Organization", dialog).getByLabelText("Name"), "Acme");
    expect(add).toHaveProperty("disabled", true);
    await user.type(group("First Connection", dialog).getByLabelText("Name"), "Nonprod");
    expect(add).toHaveProperty("disabled", true);
    await user.type(group("First Connection", dialog).getByLabelText("Hostname"), "c.acme.example");
    expect(add).toHaveProperty("disabled", false);

    await user.clear(group("First Connection", dialog).getByLabelText("Local port"));
    expect(add).toHaveProperty("disabled", true);
  });

  test("sends what was typed, and opens the new organization", async () => {
    const app = fakeApp(view(), { add_organization: () => "o-acme" });
    const { user, dialog } = await openAddSheet();
    await fillIn(user, dialog);
    await user.click(within(dialog).getByRole("button", { name: "Add and Sign In" }));

    expect(app.sent("add_organization")).toEqual([
      {
        organization: {
          name: "Acme",
          connections: [
            {
              name: "Nonprod",
              hostname: "connect.acme.example",
              localPort: 41002,
              addressPatterns: ["*.internal.acme.example", "grafana.acme.example"],
              services: [],
            },
          ],
        },
      },
    ]);
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    await app.send(view({ organizations: [organization({ session: "signingIn" })] }));
    expect(screen.getByRole("heading", { level: 1, name: "Acme" })).toBeTruthy();
    expect(screen.getByText("Signing in…", { selector: ".toolbar-subtitle" })).toBeTruthy();
  });

  test("a local port that is not a number is sent as 0 for the app to refuse", async () => {
    const app = fakeApp(view(), {
      add_organization: () => {
        throw refusal([{ field: "localPort", message: "Enter a port from 1024 to 65535." }]);
      },
    });
    const { user, dialog } = await openAddSheet();
    await fillIn(user, dialog);
    const port = group("First Connection", dialog).getByLabelText("Local port");
    await user.clear(port);
    await user.type(port, "80a");
    await user.click(within(dialog).getByRole("button", { name: "Add and Sign In" }));

    expect(app.sent("add_organization")[0]).toMatchObject({
      organization: { connections: [{ localPort: 0 }] },
    });
    const problem = await group("First Connection", dialog).findByRole("alert");
    expect(problem.textContent).toBe("Enter a port from 1024 to 65535.");
    expect(port.getAttribute("aria-invalid")).toBe("true");
  });

  test("shows each problem under its own field and keeps what was typed", async () => {
    fakeApp(view(), {
      add_organization: () => {
        throw refusal([
          { field: "organizationName", message: "Acme is already added." },
          { field: "hostname", message: "Enter a hostname such as connect.acme.example." },
          { field: "addressPatterns", message: "*.example is too wide." },
        ]);
      },
    });
    const { user, dialog } = await openAddSheet();
    await fillIn(user, dialog);
    await user.click(within(dialog).getByRole("button", { name: "Add and Sign In" }));

    const organizationGroup = group("Organization", dialog);
    expect((await organizationGroup.findByRole("alert")).textContent).toBe("Acme is already added.");
    expect(organizationGroup.getByLabelText("Name").getAttribute("aria-invalid")).toBe("true");

    const first = group("First Connection", dialog);
    expect(first.getByRole("alert").textContent).toBe(
      "Enter a hostname such as connect.acme.example.",
    );
    expect(first.getByLabelText("Hostname").getAttribute("aria-invalid")).toBe("true");
    expect(first.getByLabelText("Name").getAttribute("aria-invalid")).toBeNull();

    const addresses = group("Addresses", dialog);
    expect(addresses.getByRole("alert").textContent).toBe("*.example is too wide.");
    expect(addresses.getByRole("textbox").getAttribute("aria-invalid")).toBe("true");

    expect(first.getByLabelText("Hostname")).toHaveProperty("value", "connect.acme.example");
    expect(sheet("Add Organization")).toBeTruthy();
  });

  test("a refusal with only a message shows it in the sheet", async () => {
    fakeApp(view(), {
      add_organization: () => {
        throw refusal([], "The organizations cannot be saved: disk full.");
      },
    });
    const { user, dialog } = await openAddSheet();
    await fillIn(user, dialog);
    await user.click(within(dialog).getByRole("button", { name: "Add and Sign In" }));
    expect((await within(dialog).findByRole("alert")).textContent).toBe(
      "The organizations cannot be saved: disk full.",
    );
    // Not busy any more: the person can try again.
    expect(within(dialog).getByRole("button", { name: "Add and Sign In" })).toHaveProperty(
      "disabled",
      false,
    );
  });

  test("a port typed before the suggestion arrives is kept", async () => {
    let suggest: (port: number) => void = () => {};
    fakeApp(view(), {
      suggest_port: () => new Promise<number>((resolve) => (suggest = resolve)),
    });
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole("button", { name: "Add organization" }));
    const dialog = sheet("Add Organization");
    await user.type(group("First Connection", dialog).getByLabelText("Local port"), "42000");
    await act(async () => suggest(41002));
    expect(group("First Connection", dialog).getByLabelText("Local port")).toHaveProperty(
      "value",
      "42000",
    );
  });

  test("Cancel closes the sheet and changes nothing", async () => {
    const app = fakeApp(view());
    const { user, dialog } = await openAddSheet();
    await fillIn(user, dialog);
    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(app.changes()).toEqual([]);
    expect(screen.getByRole("heading", { name: "No organizations yet" })).toBeTruthy();
  });
});

describe("Edit Organization", () => {
  const two = view({
    organizations: [
      organization({
        connections: [connection(), connection({ id: "c-prod", name: "Prod", localPort: 41003 })],
      }),
    ],
  });

  async function openEdit() {
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole("button", { name: /^Acme/ }));
    await user.click(screen.getByRole("button", { name: "Edit organization" }));
    return { user, dialog: sheet("Edit Organization") };
  }

  test("shows the name only, and Save renames", async () => {
    const app = fakeApp(two);
    const { user, dialog } = await openEdit();
    const name = within(dialog).getByLabelText("Name");
    expect(name).toHaveProperty("value", "Acme");
    expect(within(dialog).queryByLabelText("Hostname")).toBeNull();

    await user.clear(name);
    await user.type(name, "Acme Corp");
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(app.sent("rename_organization")).toEqual([
      { organizationId: "o-acme", name: "Acme Corp" },
    ]);
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  test("an empty name cannot be saved", async () => {
    fakeApp(two);
    const { user, dialog } = await openEdit();
    await user.clear(within(dialog).getByLabelText("Name"));
    expect(within(dialog).getByRole("button", { name: "Save" })).toHaveProperty("disabled", true);
  });

  test("Remove asks first; Cancel there removes nothing", async () => {
    const app = fakeApp(two);
    const { user, dialog } = await openEdit();
    await user.click(within(dialog).getByRole("button", { name: "Remove Organization…" }));
    const confirm = sheet("Remove Acme?");
    expect(within(confirm).getByText(/deletes its sign-in from this Mac/)).toBeTruthy();
    await user.click(within(confirm).getByRole("button", { name: "Cancel" }));
    expect(sheet("Edit Organization")).toBeTruthy();
    expect(app.changes()).toEqual([]);
  });

  test("Return on the Remove question removes nothing", async () => {
    const app = fakeApp(two);
    const { user, dialog } = await openEdit();
    await user.click(within(dialog).getByRole("button", { name: "Remove Organization…" }));
    await user.keyboard("{Enter}");
    expect(sheet("Edit Organization")).toBeTruthy();
    expect(app.changes()).toEqual([]);
  });

  test("Remove, once confirmed, removes it and goes back to the Overview", async () => {
    const app = fakeApp(two);
    const { user, dialog } = await openEdit();
    await user.click(within(dialog).getByRole("button", { name: "Remove Organization…" }));
    await user.click(within(sheet("Remove Acme?")).getByRole("button", { name: "Remove" }));
    expect(app.sent("remove_organization")).toEqual([{ organizationId: "o-acme" }]);
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(screen.getByRole("heading", { level: 1, name: "Overview" })).toBeTruthy();
  });
});
