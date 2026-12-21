/**
 * One test's world: a temporary folder with its own HOME, the app copied in, fake cloudflared,
 * fake networksetup and fake `open`, and the app started in a sandbox that may not run the real
 * `networksetup`, `open` or `pbcopy`, nor reach anything but this Mac's loopback.
 */
import { spawn, execFileSync, type ChildProcess } from "node:child_process";
import {
  appendFileSync,
  chmodSync,
  cpSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  realpathSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir, userInfo } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { Page } from "./page.ts";
import { Session, ready } from "./webdriver.ts";
import { freePort, type Running } from "./net.ts";
import { until, within } from "./wait.ts";

export const REPO = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
export const IDENTIFIER = "io.github.joeteerawit.multi-zt-client.e2e";
const TARGET = process.env.CARGO_TARGET_DIR ?? join(REPO, "src-tauri/target");
/** Where `e2e/build.sh` put the builds. */
export const BUILD = process.env.E2E_BUILD ?? join(TARGET, "e2e");
export const ARTIFACTS = process.env.E2E_ARTIFACTS ?? join(BUILD, "artifacts");
export const APP_NAME = "Multi ZT Client.app";

/** The services the fake networksetup knows; Thunderbolt Bridge is disabled. */
export const SERVICES = ["Wi-Fi", "USB 10/100/1000 LAN", "*Thunderbolt Bridge"];
/** Wi-Fi's earlier Automatic Proxy, off, which the app must put back. */
export const EARLIER_URL = "http://wpad.acme.example/proxy.pac";

function sandboxProfile(world: string): string {
  const home = userInfo().homedir;
  const quote = (path: string) => JSON.stringify(path);
  const denyWrite = [
    join(home, "Library/Application Support/io.github.joeteerawit.multi-zt-client"),
    join(home, "Library/Logs/io.github.joeteerawit.multi-zt-client"),
    join(home, "Library/LaunchAgents"),
    join(home, "Library/Keychains"),
    "/Applications",
  ];
  return [
    "(version 1)",
    "(allow default)",
    '(deny process-exec (literal "/usr/sbin/networksetup") (literal "/usr/bin/open") (literal "/usr/bin/pbcopy") (literal "/usr/bin/osascript") (literal "/usr/bin/security"))',
    `(deny file-write* ${denyWrite.map((path) => `(subpath ${quote(path)})`).join(" ")})`,
    `(deny file-read* file-write* (subpath ${quote(join(REPO, ".keys"))}))`,
    '(deny network-outbound (remote ip "*:*"))',
    '(allow network-outbound (remote ip "localhost:*"))',
    `; this world: ${world}`,
  ].join("\n");
}

export class App {
  readonly exited: Promise<number | null>;
  readonly world: World;
  readonly process: ChildProcess;
  readonly page: Page;
  private constructor(world: World, process: ChildProcess, page: Page) {
    this.world = world;
    this.process = process;
    this.page = page;
    this.exited = new Promise((done) => {
      if (process.exitCode !== null) done(process.exitCode);
      process.once("exit", (code) => done(code));
    });
  }

  static async start(world: World, binary: string, env: Record<string, string>): Promise<App> {
    const port = await freePort();
    const output = join(world.root, "app-output.log");
    appendFileSync(output, `--- start ${new Date().toISOString()} ${binary}\n`);
    const child = spawn("/usr/bin/sandbox-exec", ["-p", sandboxProfile(world.root), binary], {
      cwd: world.root,
      env: {
        HOME: world.home,
        // The fake `open` comes first; the sandbox would stop the real one anyway.
        PATH: `${world.bin}:/usr/bin:/bin:/usr/sbin:/sbin`,
        TMPDIR: world.tmp,
        TAURI_WEBDRIVER_PORT: String(port),
        MZTC_CLOUDFLARED: join(world.bin, "cloudflared"),
        MZTC_NETWORKSETUP: join(world.bin, "networksetup"),
        // A debug build checks for updates only here, never on GitHub.
        MZTC_UPDATE_ENDPOINT: world.updateEndpoint,
        ...env,
      },
      stdio: ["ignore", "pipe", "pipe"],
    });
    child.stdout?.on("data", (data) => appendFileSync(output, data));
    child.stderr?.on("data", (data) => appendFileSync(output, data));
    world.started.push(child);
    const exitedEarly = new Promise<never>((_, reject) =>
      child.once("exit", (code) => reject(new Error(`the app exited with ${code} while starting`))),
    );
    exitedEarly.catch(() => {});
    await Promise.race([until("the WebDriver server in the app", () => ready(port)), exitedEarly]);
    const session = await Session.start(port);
    const page = new Page(session);
    const app = new App(world, child, page);
    world.app = app;
    await app.window("main");
    return app;
  }

  /** Talks to the window with this label from now on: `main` or `menu`. */
  async window(label: "main" | "menu") {
    await until(`the ${label} window`, async () => (await this.page.session.windows()).includes(label));
    await this.page.session.switchTo(label);
  }

  /** Quit and Disconnect All, from the menu bar popover, as a person quits. */
  async quit() {
    await this.window("menu");
    await this.page.click("button", "Quit and Disconnect All").catch((error: unknown) => {
      // The app may be gone before it answers the click.
      if (this.process.exitCode === null) throw error;
    });
    await within(this.exited, "the app to quit");
  }

  /** `kill -9`: no exit handler runs. */
  async kill() {
    this.process.kill("SIGKILL");
    await this.exited;
  }
}

export class World {
  readonly root: string;
  readonly home: string;
  readonly bin: string;
  readonly state: string;
  readonly network: string;
  readonly tmp: string;
  readonly started: ChildProcess[] = [];
  readonly servers: Running[] = [];
  updateEndpoint = "http://127.0.0.1:9/latest.json";
  app: App | null = null;
  readonly name: string;

  constructor(name: string) {
    this.name = name;
    // The real path: Tauri refuses to start from a path with a symlink, such as /var.
    this.root = realpathSync(mkdtempSync(join(tmpdir(), `mztc-e2e-${name}-`)));
    this.home = join(this.root, "home");
    this.bin = join(this.root, "bin");
    this.state = join(this.root, "fake-cloudflared");
    this.network = join(this.root, "fake-networksetup");
    this.tmp = join(this.root, "tmp");
    for (const dir of [this.home, this.bin, this.state, this.network, this.tmp, join(this.root, "Applications")]) {
      mkdirSync(dir, { recursive: true });
    }
    const script = (name: string, text: string) => {
      writeFileSync(join(this.bin, name), text);
      chmodSync(join(this.bin, name), 0o755);
    };
    const fake = (name: string) => join(REPO, "e2e/fakes", name);
    script(
      "cloudflared",
      `#!/bin/sh\nexec '${process.execPath}' --no-warnings '${fake("cloudflared.ts")}' --state '${this.state}' "$@"\n`,
    );
    script("networksetup", readFileSync(fake("networksetup.sh"), "utf8").replace("state='STATE'", `state='${this.network}'`));
    // The browser: records the link it was asked to open, and opens nothing.
    script("open", `#!/bin/sh\nprintf '%s\\n' "$*" >> '${join(this.state, "opened")}'\n`);
    writeFileSync(join(this.network, "services"), `${SERVICES.join("\n")}\n`);
    this.setAutoProxy("Wi-Fi", EARLIER_URL, false);
    writeFileSync(join(this.state, "routes.json"), "{}");
  }

  /** Copies a build into this world's Applications folder and returns its binary. */
  install(bundle = join(BUILD, "app", APP_NAME)): string {
    const target = join(this.root, "Applications", APP_NAME);
    rmSync(target, { recursive: true, force: true });
    // A clone on APFS: instant, and the copy can be replaced by an update.
    execFileSync("/bin/cp", ["-Rc", bundle, target]);
    return join(target, "Contents/MacOS/multi-zt-client");
  }

  start(binary = join(this.root, "Applications", APP_NAME, "Contents/MacOS/multi-zt-client"), env = {}) {
    return App.start(this, binary, env);
  }

  get dataDir() {
    return join(this.home, "Library/Application Support", IDENTIFIER);
  }

  get logDir() {
    return join(this.home, "Library/Logs", IDENTIFIER);
  }

  /** Lets `name:port` through the Connection with this hostname, to a local port. */
  route(hostname: string, destination: string, port: number) {
    const file = join(this.state, "routes.json");
    const routes = JSON.parse(readFileSync(file, "utf8")) as Record<string, Record<string, number>>;
    routes[hostname] = { ...routes[hostname], [destination]: port };
    writeFileSync(`${file}.tmp`, JSON.stringify(routes));
    execFileSync("/bin/mv", [`${file}.tmp`, file]);
  }

  /** The links the app opened in the "browser". */
  opened(): string[] {
    const file = join(this.state, "opened");
    return existsSync(file) ? readFileSync(file, "utf8").split("\n").filter(Boolean) : [];
  }

  /** The fake cloudflared processes that were started, as `[pid, hostname]`. */
  cloudflareds(): [number, string][] {
    const file = join(this.state, "started");
    if (!existsSync(file)) return [];
    return readFileSync(file, "utf8")
      .split("\n")
      .filter(Boolean)
      .map((line) => line.split(" ") as [string, string])
      .map(([pid, hostname]) => [Number(pid), hostname]);
  }

  setOffline(hostname: string, offline: boolean) {
    const file = join(this.state, `offline-${hostname}`);
    if (offline) writeFileSync(file, "");
    else rmSync(file, { force: true });
  }

  private proxyFile(kind: "url" | "auto", service: string) {
    return join(this.network, `${kind}-${Buffer.from(service).toString("hex")}`);
  }

  setAutoProxy(service: string, url: string, enabled: boolean) {
    writeFileSync(this.proxyFile("url", service), url);
    writeFileSync(this.proxyFile("auto", service), enabled ? "Yes" : "No");
  }

  /** A service's Automatic Proxy in the fake: its URL (null if never set) and whether it is on. */
  autoProxy(service: string): { url: string | null; enabled: boolean } {
    const url = this.proxyFile("url", service);
    const auto = this.proxyFile("auto", service);
    return {
      url: existsSync(url) ? readFileSync(url, "utf8") : null,
      enabled: existsSync(auto) && readFileSync(auto, "utf8") === "Yes",
    };
  }

  /** Every process of this world still running: the app, its helper, fakes. */
  processes(): string[] {
    try {
      return execFileSync("/usr/bin/pgrep", ["-lf", this.root], { encoding: "utf8" })
        .split("\n")
        .filter(Boolean);
    } catch {
      return [];
    }
  }

  /** Saves the window, the app's log and the fakes' records for a failed test. */
  async saveArtifacts(test: string) {
    const dir = join(ARTIFACTS, `${test.replace(/[^\w-]+/g, "-")}-${Date.now()}`);
    mkdirSync(dir, { recursive: true });
    try {
      if (this.app && this.app.process.exitCode === null) {
        await this.app.window("main");
        writeFileSync(join(dir, "window.png"), await this.app.page.session.screenshot());
        writeFileSync(join(dir, "window.txt"), await this.app.page.text());
      }
    } catch (error) {
      writeFileSync(join(dir, "screenshot-failed.txt"), String(error));
    }
    for (const [from, to] of [
      [this.logDir, "app-log"],
      [join(this.root, "app-output.log"), "app-output.log"],
      [this.state, "fake-cloudflared"],
      [this.network, "fake-networksetup"],
    ] as const) {
      if (existsSync(from)) cpSync(from, join(dir, to), { recursive: true });
    }
    // Tokens of the fake are made up, but they are not needed to read a failure.
    for (const file of readdirSync(dir, { recursive: true, encoding: "utf8" })) {
      if (file.endsWith("-token")) rmSync(join(dir, file), { force: true });
    }
    process.stderr.write(`e2e: saved the window and logs of "${test}" in ${dir}\n`);
  }

  /** Stops everything this world started and removes it. */
  async cleanup() {
    for (const child of this.started) if (child.exitCode === null) child.kill("SIGTERM");
    await until("the app to stop", () => this.started.every((child) => child.exitCode !== null || child.signalCode !== null), 30_000).catch(
      () => this.started.forEach((child) => child.kill("SIGKILL")),
    );
    await Promise.all(this.servers.map((server) => server.close()));
    // The watchdog helper ends the fake cloudflareds once the app is gone.
    const left = await until("the helper and the fakes to stop", () => this.processes().length === 0, 30_000).then(
      () => [],
      () => {
        const left = this.processes();
        try {
          execFileSync("/usr/bin/pkill", ["-KILL", "-f", this.root]);
        } catch {
          // gone meanwhile
        }
        return left;
      },
    );
    rmSync(this.root, { recursive: true, force: true });
    if (left.length > 0) throw new Error(`processes were left behind: ${left.join("; ")}`);
  }
}

/** Runs a journey in a fresh world; on failure saves the window and logs first. */
export async function inWorld(name: string, journey: (world: World) => Promise<void>) {
  const world = new World(name);
  try {
    await journey(world);
  } catch (error) {
    await world.saveArtifacts(name);
    throw error;
  } finally {
    await world.cleanup();
  }
}
