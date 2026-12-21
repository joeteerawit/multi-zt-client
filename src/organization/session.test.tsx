import { describe, expect, test } from "vitest";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { App } from "../app/App";
import { connection, fakeApp, organization, refusal, view } from "../test/backend";
import type { Organization } from ".";

function one(change: Partial<Organization>) {
  return view({ organizations: [organization(change)] });
}

async function openOrganization() {
  const user = userEvent.setup();
  render(<App />);
  await user.click(await screen.findByRole("button", { name: /^Acme/ }));
  return user;
}

function subtitle() {
  return document.querySelector(".toolbar-subtitle")?.textContent;
}

describe("Session", () => {
  test("signed out: Sign In on the organization and on each connection", async () => {
    const app = fakeApp(one({ session: "signedOut", email: null }));
    const user = await openOrganization();
    expect(subtitle()).toBe("Signed out");
    expect(screen.queryByRole("switch")).toBeNull();
    await user.click(screen.getByRole("button", { name: "Sign In…" }));
    await user.click(screen.getByRole("button", { name: "Sign in to Acme, Nonprod" }));
    expect(app.sent("sign_in")).toEqual([
      { organizationId: "o-acme", connectionId: null },
      { organizationId: "o-acme", connectionId: "c-nonprod" },
    ]);
  });

  test("the sidebar and the Overview say signed out", async () => {
    fakeApp(one({ session: "signedOut" }));
    render(<App />);
    const row = await screen.findByRole("button", { name: /^Acme/ });
    expect(within(row).getByText("Signed out")).toBeTruthy();
    const overview = screen.getByRole("region", { name: "Acme" });
    expect(within(overview).getByText("Signed out")).toBeTruthy();
  });

  test("signing in: Cancel Sign-In, and the connection says what to do", async () => {
    const app = fakeApp(one({ session: "signingIn", signInConnectionId: "c-nonprod" }));
    const user = await openOrganization();
    expect(subtitle()).toBe("Signing in…");
    const nonprod = within(screen.getByRole("region", { name: "Nonprod" }));
    expect(nonprod.getByText("Signing in…")).toBeTruthy();
    await app.send(
      one({ session: "signingIn", signInConnectionId: "c-nonprod", signInLinkOpened: true }),
    );
    expect(nonprod.getByText("Finish signing in in your browser.")).toBeTruthy();
    await user.click(nonprod.getByRole("button", { name: "Cancel the sign-in to Acme" }));
    await user.click(screen.getByRole("button", { name: "Cancel Sign-In" }));
    expect(app.sent("cancel_sign_in")).toEqual([
      { organizationId: "o-acme" },
      { organizationId: "o-acme" },
    ]);
  });

  test("active: who is signed in, until when, and Sign Out", async () => {
    const today = new Date();
    today.setHours(18, 30, 0, 0);
    const until = today.getTime() / 1000;
    const app = fakeApp(one({ expiresAt: until }));
    const user = await openOrganization();
    // In the Mac's own time format: today's time only.
    const time = new Intl.DateTimeFormat(undefined, { hour: "2-digit", minute: "2-digit" });
    expect(subtitle()).toBe(`Signed in as sam@acme.example, until ${time.format(today)}`);
    await user.click(screen.getByRole("button", { name: "Sign Out" }));
    expect(app.sent("sign_out")).toEqual([{ organizationId: "o-acme" }]);
  });

  test("ended: Session ended and Sign In, no switch", async () => {
    fakeApp(one({ session: "ended" }));
    await openOrganization();
    expect(subtitle()).toBe("Session ended");
    expect(screen.queryByRole("switch")).toBeNull();
    expect(screen.getByRole("button", { name: "Sign in to Acme, Nonprod" })).toBeTruthy();
  });

  test("a failed sign-in says why", async () => {
    fakeApp(one({ session: "signedOut", signInError: "The browser did not open." }));
    await openOrganization();
    expect(screen.getByRole("alert").textContent).toBe("Sign-in failed. The browser did not open.");
  });

  test("without an organization token each connection signs in on its own", async () => {
    fakeApp(
      one({
        organizationToken: false,
        connections: [
          connection({ state: "on", on: true }),
          connection({ id: "c-prod", name: "Prod", needsSignIn: true }),
        ],
      }),
    );
    await openOrganization();
    expect(screen.getByText(/each connection signs in on its own/)).toBeTruthy();
    const prod = within(screen.getByRole("region", { name: "Prod" }));
    expect(prod.getByText("Needs its own sign-in")).toBeTruthy();
    expect(prod.getByRole("button", { name: "Sign in to Acme, Prod" })).toBeTruthy();
  });
});

describe("Connection states", () => {
  function state(change: Parameters<typeof connection>[0]) {
    return one({ connections: [connection(change)] });
  }

  test.each([
    ["connecting", null, "Connecting…", true],
    ["reconnecting", null, "Reconnecting…", true],
    ["portInUse", "another app listens on 41001", "Port in use: another app listens on 41001", false],
  ] as const)("%s shows its text and the switch", async (name, reason, text, on) => {
    fakeApp(state({ state: name, on: true, reason }));
    await openOrganization();
    const nonprod = within(screen.getByRole("region", { name: "Nonprod" }));
    expect(nonprod.getByText(text)).toBeTruthy();
    expect(nonprod.getByRole("switch", { name: "Acme, Nonprod" }).getAttribute("aria-checked")).toBe(
      String(on),
    );
  });

  test("failed shows why and Retry turns it on again", async () => {
    const app = fakeApp(state({ state: "failed", on: true, reason: "cloudflared exited" }));
    const user = await openOrganization();
    const nonprod = within(screen.getByRole("region", { name: "Nonprod" }));
    expect(nonprod.getByText("Failed: cloudflared exited")).toBeTruthy();
    await user.click(nonprod.getByRole("button", { name: "Retry Acme, Nonprod" }));
    expect(app.sent("set_connection_on")).toEqual([{ connectionId: "c-nonprod", on: true }]);
  });

  test("the Overview counts the connections that are on", async () => {
    fakeApp(
      one({
        connections: [
          connection({ state: "on", on: true }),
          connection({ id: "c-prod", name: "Prod" }),
        ],
      }),
    );
    render(<App />);
    expect(await screen.findByText("1 of 2 connections on")).toBeTruthy();
    expect(within(screen.getByRole("button", { name: /^Acme/ })).getByText("1 of 2")).toBeTruthy();
  });
});

describe("Switches", () => {
  test("turn a connection on and off from the Overview and the organization", async () => {
    const app = fakeApp(one({}));
    const user = userEvent.setup();
    render(<App />);
    const overviewSwitch = await screen.findByRole("switch", { name: "Acme, Nonprod" });
    expect(overviewSwitch.getAttribute("aria-checked")).toBe("false");
    await user.click(overviewSwitch);
    expect(app.sent("set_connection_on")).toEqual([{ connectionId: "c-nonprod", on: true }]);

    await app.send(one({ connections: [connection({ state: "on", on: true })] }));
    await user.click(screen.getByRole("button", { name: /^Acme/ }));
    const pageSwitch = screen.getByRole("switch", { name: "Acme, Nonprod" });
    expect(pageSwitch.getAttribute("aria-checked")).toBe("true");
    await user.click(pageSwitch);
    expect(app.sent("set_connection_on")[1]).toEqual({ connectionId: "c-nonprod", on: false });
  });

  test("a refused switch is reported and stays as the app says", async () => {
    fakeApp(one({}), {
      set_connection_on: () => {
        throw refusal([], "Acme is signed out.");
      },
    });
    const user = userEvent.setup();
    render(<App />);
    const toggle = await screen.findByRole("switch", { name: "Acme, Nonprod" });
    await user.click(toggle);
    const report = await screen.findByRole("alert");
    expect(within(report).getByText("Acme is signed out.")).toBeTruthy();
    expect(toggle.getAttribute("aria-checked")).toBe("false");
    await user.click(within(report).getByRole("button", { name: "OK" }));
    expect(screen.queryByRole("alert")).toBeNull();
  });
});
