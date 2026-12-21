/**
 * The first proof: a debug build of the real app starts, isolated, and a click in its window
 * works. Also: it starts empty, and it took nothing from the installed app.
 */
import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { inWorld } from "./lib/world.ts";

test("the real app starts empty, and Add organization opens its sheet", () =>
  inWorld("start", async (world) => {
    world.install();
    const app = await world.start();
    const page = app.page;
    await page.find("heading", "No organizations yet");
    await page.click("button", "Add organization");
    const sheet = { role: "dialog", name: "Add Organization" } as const;
    await page.find("textbox", "Hostname", sheet);
    await page.click("button", "Cancel", sheet);
    await page.gone("dialog", "Add Organization");
    // Its data and log are in its own HOME, under its own identifier.
    assert.ok(existsSync(world.dataDir), `${world.dataDir} exists`);
    assert.ok(existsSync(world.logDir), `${world.logDir} exists`);
    await app.quit();
  }));
