/**
 * The main journey, as a person goes through it: first start, two Organizations added by
 * typing and signed in, the Automatic Proxy, data through the PAC-selected local ports, a
 * database Service, a dropped connection, quit and start again, and a hard kill.
 */
import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { join } from "node:path";
import {
  answers,
  echoServer,
  freePort,
  httpThroughSocks,
  proxyFor,
  socksPort,
  talk,
  throughSocks,
  webServer,
} from "./lib/net.ts";
import {
  addDatabase,
  addOrganization,
  answerAutomaticProxy,
  connectionOn,
  openOrganization,
  signInOpened,
} from "./lib/steps.ts";
import { until } from "./lib/wait.ts";
import { EARLIER_URL, inWorld, type World } from "./lib/world.ts";

const ACME = "connect.acme.example";
const GLOBEX = "connect.globex.example";
const ACME_WEB = "web.internal.acme.example";
const GLOBEX_WEB = "web.internal.globex.example";
const ORDERS = "orders-db.internal.acme.example";

/** The PAC URL the app set on Wi-Fi, once it is set and on. */
function pacUrl(world: World): Promise<string> {
  // The app sets every enabled service, one after the other.
  return until("the Automatic Proxy of every enabled service to point at the app", () => {
    const wifi = world.autoProxy("Wi-Fi");
    const lan = world.autoProxy("USB 10/100/1000 LAN");
    const set = wifi.enabled && lan.enabled && wifi.url === lan.url;
    return set && wifi.url?.startsWith("http://127.0.0.1:") ? wifi.url : null;
  });
}

/** The earlier setting is back on every service. */
async function restored(world: World) {
  await until("the earlier Automatic Proxy to come back", () => {
    const wifi = world.autoProxy("Wi-Fi");
    const lan = world.autoProxy("USB 10/100/1000 LAN");
    return wifi.url === EARLIER_URL && !wifi.enabled && !lan.enabled;
  });
  assert.equal(world.autoProxy("Thunderbolt Bridge").url, null, "a disabled service is never touched");
}

test("from the first start to data through two organizations, quit, start again, kill", () =>
  inWorld("connections", async (world) => {
    const acmeWeb = await webServer("hello from acme");
    const globexWeb = await webServer("hello from globex");
    const orders = await echoServer("orders");
    world.servers.push(acmeWeb, globexWeb, orders);
    world.route(ACME, `${ACME_WEB}:80`, acmeWeb.port);
    world.route(ACME, `${ORDERS}:5432`, orders.port);
    world.route(GLOBEX, `${GLOBEX_WEB}:80`, globexWeb.port);
    const acmePort = await freePort();
    const globexPort = await freePort();
    const ordersPort = await freePort();

    world.install();
    let app = await world.start();
    let page = app.page;

    // First start: nothing yet, and nothing asked.
    await page.find("heading", "No organizations yet");

    // Add Acme by typing; Add and Sign In opens the sign-in page, where the fake approves.
    await addOrganization(page, {
      name: "Acme",
      connection: "Nonprod",
      hostname: ACME,
      port: acmePort,
      addresses: "*.internal.acme.example",
    });
    await signInOpened(world, ACME);
    await page.waitForText("Signed in as sam@acme.example");

    // The first Connection on: the app asks before it changes the Automatic Proxy. The
    // window behind the question is inert until it is answered.
    await page.find("dialog", "Let browsers use your connections?");
    assert.deepEqual(world.autoProxy("Wi-Fi"), { url: EARLIER_URL, enabled: false }, "nothing changed before the answer");
    await answerAutomaticProxy(page, true);
    await connectionOn(page, "Acme", "Nonprod");
    let pac = await pacUrl(world);

    // Data flows: the PAC file picks Acme's local port, and the page behind the tunnel answers.
    assert.equal(socksPort(await proxyFor(pac, ACME_WEB)), acmePort);
    assert.equal(await proxyFor(pac, "www.example.org"), "DIRECT");
    assert.equal(await proxyFor(pac, ACME), "DIRECT", "the sign-in host never goes into the tunnel");
    assert.equal(await httpThroughSocks(acmePort, ACME_WEB), "hello from acme");

    // A second Organization, on at the same time: each reaches only its own names.
    await addOrganization(page, {
      name: "Globex",
      connection: "Prod",
      hostname: GLOBEX,
      port: globexPort,
      addresses: "*.internal.globex.example",
    });
    await signInOpened(world, GLOBEX);
    await connectionOn(page, "Globex", "Prod");
    // A new address list is a new file, at a new URL.
    pac = await until("a new PAC URL", async () => {
      const url = await pacUrl(world);
      return url !== pac ? url : null;
    });
    assert.equal(socksPort(await proxyFor(pac, GLOBEX_WEB)), globexPort);
    assert.equal(socksPort(await proxyFor(pac, ACME_WEB)), acmePort);
    assert.equal(await httpThroughSocks(globexPort, GLOBEX_WEB), "hello from globex");
    assert.equal(await httpThroughSocks(acmePort, ACME_WEB), "hello from acme");
    await assert.rejects(throughSocks(globexPort, ACME_WEB, 80), /CONNECT .* failed/);
    await page.click("button", "Overview");
    await page.waitForText("2 of 2 connections on");

    // Turn Acme off: its names stop working, and do not fall back to the internet.
    await page.click("switch", "Acme, Nonprod");
    await until("Acme's local port to close", async () => !(await answers(acmePort)));
    await page.waitForText("1 of 2 connections on");
    assert.equal(socksPort(await proxyFor(pac, ACME_WEB)), acmePort);
    await assert.rejects(httpThroughSocks(acmePort, ACME_WEB), /ECONNREFUSED/);
    assert.equal(await httpThroughSocks(globexPort, GLOBEX_WEB), "hello from globex");
    await page.click("switch", "Acme, Nonprod");
    await connectionOn(page, "Acme", "Nonprod");

    // A database Service: any client connects to its local port.
    await openOrganization(page, "Acme");
    await addDatabase(page, {
      connection: "Nonprod",
      name: "Orders database",
      host: ORDERS,
      port: 5432,
      localPort: ordersPort,
    });
    await page.waitForText(`127.0.0.1:${ordersPort}`);
    assert.equal(await until("the database through its local port", () => talk(ordersPort, "ping\n")), "orders: ping\n");

    // The connection drops: the window says it reconnects, and it comes back by itself.
    world.setOffline(ACME, true);
    const [pid] = world.cloudflareds().filter(([, hostname]) => hostname === ACME).at(-1)!;
    process.kill(pid, "SIGKILL");
    await page.waitForText("Reconnecting…");
    world.setOffline(ACME, false);
    await page.waitForTextGone("Reconnecting…");
    await connectionOn(page, "Acme", "Nonprod");
    assert.equal(await until("data after the reconnect", () => httpThroughSocks(acmePort, ACME_WEB)), "hello from acme");

    // Quit: every Connection stops and the earlier setting comes back.
    await app.quit();
    await restored(world);
    await until("the helper and the fakes to stop", () => world.processes().length === 0);
    assert.ok(!existsSync(join(world.dataDir, "previous-proxy.json")));

    // Start again: everything is still there and comes back on, without asking again.
    app = await world.start();
    page = app.page;
    await page.waitForText("2 of 2 connections on");
    pac = await pacUrl(world);
    assert.equal(await httpThroughSocks(acmePort, ACME_WEB), "hello from acme");
    assert.equal(await httpThroughSocks(globexPort, GLOBEX_WEB), "hello from globex");
    assert.equal(await until("the database again", () => talk(ordersPort, "again\n")), "orders: again\n");
    await openOrganization(page, "Acme");
    await page.waitForText("Orders database");
    assert.equal(await page.findAll("dialog", null).then((open) => open.length), 0, "no question again");

    // Kill it hard: the helper puts the earlier setting back and ends the fakes.
    await app.kill();
    await restored(world);
    await until("the helper and the fakes to stop", () => world.processes().length === 0);
    assert.ok(!(await answers(acmePort)) && !(await answers(ordersPort)));
  }));
