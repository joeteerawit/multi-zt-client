import { describe, expect, test } from "vitest";
import { render, screen, waitFor, within } from "@testing-library/react";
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
const grafana: Service = {
  kind: "webApp",
  name: "Grafana",
  url: "https://grafana.internal.acme.example",
};
const cluster: Service = {
  kind: "kubernetesCluster",
  name: "Staging cluster",
  server: "https://k8s.internal.acme.example:6443",
};

function withServices(state: "off" | "on" = "off", problems: (string | null)[] = [null, null, null]) {
  return view({
    organizations: [
      organization({
        connections: [
          connection({
            services: [orders, grafana, cluster],
            serviceProblems: problems,
            on: state === "on",
            state,
          }),
        ],
      }),
    ],
  });
}

async function openOrganization() {
  const user = userEvent.setup();
  render(<App />);
  await user.click(await screen.findByRole("button", { name: /^Acme/ }));
  return user;
}

describe("Add Service", () => {
  test("the kind comes first; a database needs every field and gets a suggested local port", async () => {
    const app = fakeApp(view({ organizations: [organization()] }));
    const user = await openOrganization();
    await user.click(screen.getByRole("button", { name: "Add service to Nonprod" }));
    const dialog = sheet("Add Service to Nonprod");
    const add = within(dialog).getByRole("button", { name: "Add" });
    expect(within(dialog).queryByLabelText("Name")).toBeNull();
    expect(add).toHaveProperty("disabled", true);

    await user.click(within(dialog).getByRole("radio", { name: "Database" }));
    await waitFor(() =>
      expect(within(dialog).getByLabelText("Local port")).toHaveProperty("value", "41002"),
    );
    await user.type(within(dialog).getByLabelText("Name"), "Orders database");
    await user.type(within(dialog).getByLabelText("Host"), "orders-db.internal.acme.example");
    expect(add).toHaveProperty("disabled", true);
    await user.type(within(dialog).getByLabelText("Port"), "5432");
    expect(add).toHaveProperty("disabled", false);
    await user.click(add);

    expect(app.sent("add_service")).toEqual([
      {
        connectionId: "c-nonprod",
        service: {
          kind: "database",
          name: "Orders database",
          host: "orders-db.internal.acme.example",
          port: 5432,
          localPort: 41002,
        },
      },
    ]);
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  test("a web app sends its address; a problem shows under the fields", async () => {
    const app = fakeApp(view({ organizations: [organization()] }), {
      add_service: () => {
        throw refusal([{ field: "url", message: "Enter an https address." }]);
      },
    });
    const user = await openOrganization();
    await user.click(screen.getByRole("button", { name: "Add service to Nonprod" }));
    const dialog = sheet("Add Service to Nonprod");
    await user.click(within(dialog).getByRole("radio", { name: "Web app" }));
    await user.type(within(dialog).getByLabelText("Name"), "Grafana");
    await user.type(within(dialog).getByLabelText("Address"), "http://grafana.internal.acme.example");
    await user.click(within(dialog).getByRole("button", { name: "Add" }));

    expect(app.sent("add_service")).toEqual([
      {
        connectionId: "c-nonprod",
        service: { kind: "webApp", name: "Grafana", url: "http://grafana.internal.acme.example" },
      },
    ]);
    const fields = group("Web app", dialog);
    expect((await fields.findByRole("alert")).textContent).toBe("Enter an https address.");
    expect(fields.getByLabelText("Address").getAttribute("aria-invalid")).toBe("true");
    expect(fields.getByLabelText("Name").getAttribute("aria-invalid")).toBeNull();
  });

  test("a Kubernetes cluster sends its server", async () => {
    const app = fakeApp(view({ organizations: [organization()] }));
    const user = await openOrganization();
    await user.click(screen.getByRole("button", { name: "Add service to Nonprod" }));
    const dialog = sheet("Add Service to Nonprod");
    await user.click(within(dialog).getByRole("radio", { name: "Kubernetes" }));
    await user.type(within(dialog).getByLabelText("Name"), "Staging cluster");
    await user.type(within(dialog).getByLabelText("Server"), "https://k8s.internal.acme.example:6443");
    await user.click(within(dialog).getByRole("button", { name: "Add" }));
    expect(app.sent("add_service")).toEqual([{ connectionId: "c-nonprod", service: cluster }]);
  });

  test("Cancel changes nothing", async () => {
    const app = fakeApp(view({ organizations: [organization()] }));
    const user = await openOrganization();
    await user.click(screen.getByRole("button", { name: "Add service to Nonprod" }));
    const dialog = sheet("Add Service to Nonprod");
    await user.click(within(dialog).getByRole("radio", { name: "Web app" }));
    await user.type(within(dialog).getByLabelText("Name"), "Grafana");
    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(app.changes()).toEqual([]);
  });
});

describe("Edit Service", () => {
  test("keeps its kind and the values not changed", async () => {
    const app = fakeApp(withServices());
    const user = await openOrganization();
    await user.click(screen.getByRole("button", { name: "Edit Orders database" }));
    const dialog = sheet("Edit Service");
    expect(within(dialog).queryByRole("radio")).toBeNull();
    expect(within(dialog).getByLabelText("Host")).toHaveProperty("value", orders.host);
    const port = within(dialog).getByLabelText("Port");
    await user.clear(port);
    await user.type(port, "6432");
    await user.click(within(dialog).getByRole("button", { name: "Save" }));

    expect(app.sent("update_service")).toEqual([
      {
        connectionId: "c-nonprod",
        index: 0,
        name: "Orders database",
        service: { ...orders, port: 6432 },
      },
    ]);
    expect(app.sent("suggest_port")).toEqual([]);
  });

  test("names the right Service by index and name", async () => {
    const app = fakeApp(withServices());
    const user = await openOrganization();
    await user.click(screen.getByRole("button", { name: "Edit Staging cluster" }));
    const dialog = sheet("Edit Service");
    expect(within(dialog).getByLabelText("Server")).toHaveProperty("value", cluster.server);
    await user.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(app.sent("update_service")).toEqual([
      { connectionId: "c-nonprod", index: 2, name: "Staging cluster", service: cluster },
    ]);
  });

  test("Remove asks first, then removes it", async () => {
    const app = fakeApp(withServices());
    const user = await openOrganization();
    await user.click(screen.getByRole("button", { name: "Edit Grafana" }));
    await user.click(within(sheet("Edit Service")).getByRole("button", { name: "Remove Service…" }));
    const confirm = sheet("Remove Grafana?");
    expect(within(confirm).getByText("Grafana is removed from Nonprod.")).toBeTruthy();
    await user.click(within(confirm).getByRole("button", { name: "Cancel" }));
    expect(app.changes()).toEqual([]);
    await user.click(within(sheet("Edit Service")).getByRole("button", { name: "Remove Service…" }));
    await user.click(within(sheet("Remove Grafana?")).getByRole("button", { name: "Remove" }));
    expect(app.sent("remove_service")).toEqual([
      { connectionId: "c-nonprod", index: 1, name: "Grafana" },
    ]);
  });

  test("the sheet closes if the Service changed meanwhile", async () => {
    const app = fakeApp(withServices());
    const user = await openOrganization();
    await user.click(screen.getByRole("button", { name: "Edit Grafana" }));
    expect(sheet("Edit Service")).toBeTruthy();
    const renamed = withServices();
    renamed.organizations[0].connections[0].services[1] = { ...grafana, name: "Grafana EU" };
    await app.send(renamed);
    expect(screen.queryByRole("dialog")).toBeNull();
  });
});

describe("Service rows", () => {
  test("Open works only while the connection is on", async () => {
    const app = fakeApp(withServices("off"));
    const user = await openOrganization();
    expect(screen.getByRole("button", { name: "Open Grafana" })).toHaveProperty("disabled", true);
    await app.send(withServices("on"));
    await user.click(screen.getByRole("button", { name: "Open Grafana" }));
    expect(app.sent("open_service")).toEqual([
      { connectionId: "c-nonprod", index: 1, name: "Grafana" },
    ]);
  });

  test("Copy names the Service, says Copied and announces it", async () => {
    const app = fakeApp(withServices());
    const user = await openOrganization();
    const copy = screen.getByRole("button", { name: "Copy address: Orders database" });
    expect(within(copy.closest("li")!).getByText("127.0.0.1:15432")).toBeTruthy();
    await user.click(copy);
    expect(app.sent("copy_service")).toEqual([
      { connectionId: "c-nonprod", index: 0, name: "Orders database" },
    ]);
    await waitFor(() => expect(copy.textContent).toBe("Copied"));
    expect(await screen.findByText("Copied 127.0.0.1:15432.")).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "Copy kubectl command: Staging cluster" }));
    expect(await screen.findByText("Copied the kubectl command for Staging cluster.")).toBeTruthy();
  });

  test("a failed copy is reported at the top of the window", async () => {
    fakeApp(withServices(), {
      copy_service: () => {
        throw refusal([], "Could not copy: pbcopy exited with 1.");
      },
    });
    const user = await openOrganization();
    await user.click(screen.getByRole("button", { name: "Copy address: Orders database" }));
    expect((await screen.findByRole("alert")).textContent).toContain("Could not copy: pbcopy exited with 1.");
    expect(screen.getByRole("button", { name: "Copy address: Orders database" }).textContent).toBe("Copy");
  });

  test("a Service's problem is shown on its row and describes its button", async () => {
    fakeApp(withServices("off", [null, "grafana.internal.acme.example is already in Prod.", null]));
    await openOrganization();
    const open = screen.getByRole("button", { name: "Open Grafana" });
    expect(open.getAttribute("aria-describedby")).toBeTruthy();
    expect(document.getElementById(open.getAttribute("aria-describedby")!)?.textContent).toBe(
      "grafana.internal.acme.example is already in Prod.",
    );
  });
});

describe("Groups", () => {
  const app = (name: string, group?: string): Service => ({
    kind: "webApp",
    name,
    url: `https://${name.toLowerCase()}.internal.acme.example`,
    ...(group ? { group } : {}),
  });
  const services = [app("Kite", "Infra"), app("Orders", "API"), orders, app("Grafana", "infra")];
  const grouped = () =>
    view({
      organizations: [
        organization({
          connections: [
            connection({ services, serviceProblems: services.map(() => null), on: true, state: "on" }),
          ],
        }),
      ],
    });

  test("web apps are listed under their group, the rest first, and Open still opens the right one", async () => {
    const fake = fakeApp(grouped());
    const user = await openOrganization();
    expect(screen.getAllByRole("heading", { level: 3 }).map((h) => h.textContent)).toEqual([
      "Infra",
      "API",
    ]);
    const names = screen.getAllByRole("button", { name: /^Edit (Kite|Orders|Grafana)/ });
    expect(names.map((b) => b.getAttribute("aria-label"))).toEqual([
      "Edit Orders database",
      "Edit Kite",
      "Edit Grafana",
      "Edit Orders",
    ]);
    const infra = within(screen.getByRole("list", { name: "Infra" }));
    await user.click(infra.getByRole("button", { name: "Open Grafana" }));
    expect(fake.sent("open_service")).toEqual([
      { connectionId: "c-nonprod", index: 3, name: "Grafana" },
    ]);
  });

  test("Edit shows the group and sends the new one; an empty one is left out", async () => {
    const fake = fakeApp(grouped());
    const user = await openOrganization();
    for (const typed of ["Tools", ""]) {
      await user.click(screen.getByRole("button", { name: "Edit Kite" }));
      const field = within(sheet("Edit Service")).getByLabelText("Group");
      expect(field).toHaveProperty("value", "Infra");
      await user.clear(field);
      if (typed) await user.type(field, typed);
      await user.click(within(sheet("Edit Service")).getByRole("button", { name: "Save" }));
      await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    }
    expect(fake.sent("update_service").map((sent) => (sent as { service: Service }).service)).toEqual(
      [app("Kite", "Tools"), app("Kite")],
    );
  });
});
