/**
 * Updates from a local server, never GitHub, with packages signed by throwaway keys
 * (e2e/build.sh): a newer build installs and keeps the data; a package signed with another
 * key is refused and the app keeps running.
 */
import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fileServer, freePort, httpThroughSocks, webServer } from "./lib/net.ts";
import { addOrganization, answerAutomaticProxy, connectionOn, signInOpened } from "./lib/steps.ts";
import { until } from "./lib/wait.ts";
import { APP_NAME, BUILD, inWorld, type World } from "./lib/world.ts";

const VERSION = readFileSync(join(BUILD, "update/version"), "utf8").trim();
const PACKAGE = "Multi ZT Client.app.tar.gz";
const ACME = "connect.acme.example";
const ACME_WEB = "web.internal.acme.example";

/** Serves latest.json and the package, signed with the trusted key or with `other`. */
async function releaseServer(world: World, signedWith: "test" | "other") {
  const dir = join(BUILD, "update", signedWith === "other" ? "other" : "");
  const tarball = readFileSync(join(BUILD, "update", PACKAGE));
  const signature = readFileSync(join(dir, `${PACKAGE}.sig`), "utf8");
  let port = 0;
  const server = await fileServer(() => ({
    "/latest.json": JSON.stringify({
      version: VERSION,
      notes: "A build for the whole-app tests.",
      pub_date: "2026-12-21T00:00:00Z",
      platforms: {
        "darwin-aarch64": { signature, url: `http://127.0.0.1:${port}/package.app.tar.gz` },
      },
    }),
    "/package.app.tar.gz": tarball,
  }));
  port = server.port;
  world.servers.push(server);
  world.updateEndpoint = `http://127.0.0.1:${port}/latest.json`;
}

/** Acme added, signed in and on, with the Automatic Proxy, and a page behind it. */
async function signedIn(world: World) {
  const web = await webServer("hello from acme");
  world.servers.push(web);
  world.route(ACME, `${ACME_WEB}:80`, web.port);
  const port = await freePort();
  world.install();
  const app = await world.start();
  await addOrganization(app.page, {
    name: "Acme",
    connection: "Nonprod",
    hostname: ACME,
    port,
    addresses: "*.internal.acme.example",
  });
  await signInOpened(world, ACME);
  await answerAutomaticProxy(app.page, true);
  await connectionOn(app.page, "Acme", "Nonprod");
  return { app, port };
}

async function checkNow(world: World) {
  const page = world.app!.page;
  await page.click("button", "Settings");
  await page.click("button", "Check Now", { role: "region", name: "Updates" });
}

function bundleVersion(world: World): string {
  return execFileSync(
    "/usr/libexec/PlistBuddy",
    ["-c", "Print CFBundleShortVersionString", join(world.root, "Applications", APP_NAME, "Contents/Info.plist")],
    { encoding: "utf8" },
  ).trim();
}

/** The app processes of this world that are not the watchdog helper. */
function appProcesses(world: World): number[] {
  return world
    .processes()
    .filter((line) => line.includes("Contents/MacOS/multi-zt-client") && !line.includes("--watchdog"))
    .map((line) => Number(line.split(" ")[0]));
}

test("Restart to Update installs a newer build from a local server, and the data is kept", () =>
  inWorld("update", async (world) => {
    await releaseServer(world, "test");
    const { app, port } = await signedIn(world);
    const page = app.page;
    await checkNow(world);
    await page.click("button", "Restart to Update…", { role: "region", name: "Updates" });
    const sheet = { role: "dialog", name: `Update to version ${VERSION}` } as const;
    await page.waitForText("A build for the whole-app tests.");
    await page.click("button", "Restart to Update", sheet);

    // The old version goes; the new one, started by the old one, takes its place.
    await until("the old version to quit", () => app.process.exitCode !== null || app.process.signalCode !== null);
    assert.equal(bundleVersion(world), VERSION);
    const [relaunched] = await until("the new version to run", () => {
      const found = appProcesses(world);
      return found.length === 1 ? found : null;
    });
    const starts = () =>
      readFileSync(join(world.logDir, readLog(world)), "utf8").split(`Multi ZT Client ${VERSION} starting`).length - 1;
    await until("the new version's log", () => starts() > 0);
    await until("the new version to set the Automatic Proxy", () => world.autoProxy("Wi-Fi").enabled);
    assert.equal(starts(), 1, "the new version started once");

    // It runs outside this test's control (its parent was the old version), so end it and
    // start the new version again to look at it.
    process.kill(relaunched, "SIGTERM");
    await until("the new version to stop", () => appProcesses(world).length === 0);
    await until("its helper and the fakes to stop", () => world.processes().length === 0);
    const again = await world.start();
    // Connections that were on come back on, as at every start.
    await again.page.waitForText("1 of 1 connections on");
    await connectionOn(again.page, "Acme", "Nonprod");
    assert.equal(await until("data through the new version", () => httpThroughSocks(port, ACME_WEB)), "hello from acme");
    await again.page.click("button", "Settings");
    await again.page.find("region", "About");
    assert.match(await again.page.text(), new RegExp(`Multi ZT Client\\s+${VERSION.replace(/\./g, "\\.")}`));
    await again.quit();
  }));

test("a package signed with another key is refused, and the app keeps running", () =>
  inWorld("update-refused", async (world) => {
    await releaseServer(world, "other");
    const { app, port } = await signedIn(world);
    const page = app.page;
    const before = bundleVersion(world);
    assert.notEqual(before, VERSION);
    await checkNow(world);
    await page.waitForText(
      `Version ${VERSION} was not installed: its signature does not match, so it may not come from this project.`,
    );
    assert.equal(bundleVersion(world), before, "the app in place is unchanged");
    for (const offer of ["Restart to Update…", "Restart to Update"]) {
      assert.deepEqual(await page.findAll("button", offer), [], "nothing is offered to install");
    }
    assert.equal(app.process.exitCode, null, "the app keeps running");
    assert.equal(await httpThroughSocks(port, ACME_WEB), "hello from acme");
    await page.click("button", "Overview");
    await page.waitForText("1 of 1 connections on");
    await app.quit();
  }));

function readLog(world: World): string {
  const name = execFileSync("/bin/ls", [world.logDir], { encoding: "utf8" }).split("\n").find((file) => file.endsWith(".log"));
  if (!name) throw new Error("no log yet");
  return name;
}
