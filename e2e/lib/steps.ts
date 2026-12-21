/** What a person does in the window, step by step, by what they see. */
import type { Page } from "./page.ts";
import type { World } from "./world.ts";
import { until } from "./wait.ts";

export interface NewOrganization {
  name: string;
  connection: string;
  hostname: string;
  port: number;
  addresses: string;
}

const ADD = { role: "dialog", name: "Add Organization" } as const;

/** Adds an Organization and its first Connection by typing, and chooses Add and Sign In. */
export async function addOrganization(page: Page, organization: NewOrganization) {
  await page.click("button", "Overview");
  await page.click("button", "Add organization");
  await page.find("dialog", "Add Organization");
  await page.fill("Name", organization.name, { role: "group", name: "Organization" });
  const first = { role: "group", name: "First Connection" } as const;
  await page.fill("Name", organization.connection, first);
  await page.fill("Hostname", organization.hostname, first);
  // The app suggests a port first; the person changes it after it appeared.
  await until("a suggested local port", async () => (await page.value("Local port", first)) !== "");
  await page.fill("Local port", String(organization.port), first);
  await page.fill("Addresses to send through this connection", organization.addresses, ADD);
  await page.click("button", "Add and Sign In", ADD);
  await page.gone("dialog", "Add Organization");
}

/** Waits until the app opened the sign-in page of `hostname` in the "browser". */
export async function signInOpened(world: World, hostname: string) {
  await until(`the sign-in page of ${hostname} to open`, () =>
    world.opened().some((link) => link.startsWith(`https://${hostname}/cdn-cgi/access/cli?`)),
  );
}

export async function openOrganization(page: Page, name: string) {
  await page.click("button", { prefix: name });
  await page.find("title", name);
}

/** The switch of a Connection is on and the Connection is on, not on its way. */
export async function connectionOn(page: Page, organization: string, connection: string) {
  const label = `${organization}, ${connection}`;
  await until(`${label} to be on`, async () => {
    if (!(await page.isOn(label))) return false;
    const text = await page.text();
    return !text.includes("Connecting…") && !text.includes("Reconnecting…");
  });
}

/** The Automatic Proxy question, answered. */
export async function answerAutomaticProxy(page: Page, yes: boolean) {
  const question = { role: "dialog", name: "Let browsers use your connections?" } as const;
  await page.click("button", yes ? "Set Automatic Proxy" : "Don’t Change", question);
  await page.gone("dialog", question.name);
}

export interface Database {
  connection: string;
  name: string;
  host: string;
  port: number;
  localPort: number;
}

/** Adds a database Service to a Connection on the open Organization page. */
export async function addDatabase(page: Page, database: Database) {
  const sheet = { role: "dialog", name: `Add Service to ${database.connection}` } as const;
  await page.click("button", `Add service to ${database.connection}`);
  await page.click("radio", "Database", sheet);
  await page.fill("Name", database.name, sheet);
  await page.fill("Host", database.host, sheet);
  await page.fill("Port", String(database.port), sheet);
  await until("a suggested local port", async () => (await page.value("Local port", sheet)) !== "");
  await page.fill("Local port", String(database.localPort), sheet);
  await page.click("button", "Add", sheet);
  await page.gone("dialog", sheet.name);
}
