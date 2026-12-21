import { describe, expect, test } from "vitest";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { Menu } from "./Menu";
import { connection, fakeApp, organization, update, view } from "../test/backend";

function rowOf(name: string) {
  const label = screen.getByText(name, { selector: ".popover-row > div" });
  return within(label.closest("li")!);
}

describe("Menu bar popover", () => {
  test("says when there is nothing yet", async () => {
    fakeApp(view(), {}, "menu");
    render(<Menu />);
    expect(await screen.findByText("No organizations yet")).toBeTruthy();
  });

  test("a switch per connection, named after its organization", async () => {
    const app = fakeApp(
      view({
        organizations: [
          organization({ connections: [connection({ state: "on", on: true })] }),
          organization({
            id: "o-globex",
            name: "Globex",
            session: "ended",
            connections: [connection({ id: "c-globex", name: "Prod", hostname: "connect.globex.example" })],
          }),
        ],
      }),
      {},
      "menu",
    );
    const user = userEvent.setup();
    render(<Menu />);
    const acme = await screen.findByRole("switch", { name: "Acme, Nonprod" });
    expect(acme.getAttribute("aria-checked")).toBe("true");
    expect(rowOf("Nonprod").getByText("Acme")).toBeTruthy();
    await user.click(acme);
    expect(app.sent("set_connection_on")).toEqual([{ connectionId: "c-nonprod", on: false }]);

    const globex = screen.getByRole("switch", { name: "Globex, Prod" });
    expect(globex).toHaveProperty("disabled", true);
    expect(rowOf("Prod").getByText("Globex, sign in again")).toBeTruthy();
    // It tells the app its height, so the popover fits.
    await waitFor(() => expect(app.sent("fit_menu").length).toBeGreaterThan(0));
  });

  test("states show next to the organization", async () => {
    fakeApp(
      view({
        organizations: [
          organization({
            connections: [
              connection({ state: "reconnecting", on: true }),
              connection({ id: "c-prod", name: "Prod", needsSignIn: true }),
            ],
          }),
        ],
      }),
      {},
      "menu",
    );
    render(<Menu />);
    await screen.findByRole("switch", { name: "Acme, Nonprod" });
    expect(rowOf("Nonprod").getByText("Acme, Reconnecting…")).toBeTruthy();
    expect(rowOf("Prod").getByText("Acme, sign in again")).toBeTruthy();
    expect(screen.getByRole("switch", { name: "Acme, Prod" })).toHaveProperty("disabled", true);
  });

  test("Open, Quit and Restart to Update", async () => {
    const app = fakeApp(view(), {}, "menu");
    const user = userEvent.setup();
    const { unmount } = render(<Menu />);
    await screen.findByText("No organizations yet");
    expect(screen.queryByRole("button", { name: "Restart to Update…" })).toBeNull();
    await user.click(screen.getByRole("button", { name: "Open Multi ZT Client" }));
    await user.click(screen.getByRole("button", { name: "Quit and Disconnect All" }));
    expect(app.changes().map((call) => call.command)).toEqual(["show_main_window", "quit"]);
    unmount();

    const withUpdate = fakeApp(
      view({ update: update({ activity: "ready", ready: { version: "0.2.0", notes: "" } }) }),
      {},
      "menu",
    );
    render(<Menu />);
    await user.click(await screen.findByRole("button", { name: "Restart to Update…" }));
    expect(withUpdate.sent("review_update")).toEqual([{}]);
  });

  test("follows view events", async () => {
    const app = fakeApp(view(), {}, "menu");
    render(<Menu />);
    await screen.findByText("No organizations yet");
    await app.send(view({ organizations: [organization()] }));
    expect(screen.getByRole("switch", { name: "Acme, Nonprod" })).toBeTruthy();
    expect(screen.queryByText("No organizations yet")).toBeNull();
  });
});
