/**
 * A fake `cloudflared access tcp` for the whole-app tests, after
 * src-tauri/src/connection/fake_cloudflared.rs: the same output and the same token files, and
 * a real SOCKS5 proxy behind the Connection's local port.
 *
 * It runs as `node cloudflared.ts --state <dir> access tcp --hostname <h> --url 127.0.0.1:<p>`,
 * started by a small script the app takes for cloudflared. The app gives it only `HOME` (the
 * Organization's) and a `PATH` without `open`, so it can never open a browser.
 *
 * - It listens at once. When a client connects without a valid Connection token, it gets one
 *   silently with a valid organization token, or else starts a browser sign-in: it prints the
 *   link and waits until the link appears in `<state>/opened`, which the fake `open` writes when
 *   the app opens it. That is the person approving in the browser.
 * - With a token it serves SOCKS5. CONNECT reaches only the names in `<state>/routes.json`
 *   under this Connection's hostname, each a local port: `{ "<hostname>": { "<name>:<port>":
 *   <local port> } }`. Anything else is refused, as the far side of another tunnel would.
 * - `<state>/offline-<hostname>`: every connection fails, like a lost network.
 * - Each start appends `<pid> <hostname>` to `<state>/started`.
 */
import { appendFileSync, existsSync, mkdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { createServer, connect, type Socket } from "node:net";
import { join } from "node:path";

const AUD = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const SIGN_IN_WAIT_MS = 5 * 60 * 1000;

function flag(args: string[], name: string): string {
  const index = args.indexOf(name);
  if (index < 0 || index + 1 >= args.length) throw new Error(`missing ${name}`);
  return args[index + 1];
}

const args = process.argv.slice(2);
const state = flag(args, "--state");
const hostname = flag(args, "--hostname");
const url = flag(args, "--url");
const home = process.env.HOME ?? "";
const tokens = join(home, ".cloudflared");
const appToken = join(tokens, `${hostname}-${AUD}-token`);
// One auth domain per Organization: the hostname's parent domain.
const authDomain = `auth.${hostname.split(".").slice(1).join(".")}`;
const organizationToken = join(tokens, `${authDomain}-org-token`);

function now(): number {
  return Math.floor(Date.now() / 1000);
}

function say(level: string, message: string) {
  process.stderr.write(`${new Date().toISOString().replace(/\.\d+Z$/, "Z")} ${level} ${message}\n`);
}

function base64url(text: string): string {
  return Buffer.from(text).toString("base64url");
}

function jwt(exp: number): string {
  const header = base64url(JSON.stringify({ alg: "RS256", typ: "JWT" }));
  const payload = base64url(JSON.stringify({ aud: [AUD], email: "sam@acme.example", exp }));
  return `${header}.${payload}.c2lnbmF0dXJl`;
}

function writePrivate(path: string, contents: string) {
  mkdirSync(tokens, { recursive: true, mode: 0o700 });
  writeFileSync(`${path}.tmp`, contents, { mode: 0o600 });
  renameSync(`${path}.tmp`, path);
}

function valid(path: string): boolean {
  try {
    const payload = readFileSync(path, "utf8").trim().split(".")[1];
    const claims = JSON.parse(Buffer.from(payload, "base64url").toString()) as { exp: number };
    return claims.exp > now();
  } catch {
    return false;
  }
}

let signIn: Promise<boolean> | null = null;

/** The browser sign-in, once per process, as cloudflared's token transfer does it. */
function transfer(): Promise<boolean> {
  signIn ??= new Promise((resolve) => {
    const key = `${process.pid.toString(16)}${now().toString(16)}`;
    const redirect = encodeURIComponent(`https://${hostname}?aud=${AUD}&token=${key}`);
    const link =
      `https://${hostname}/cdn-cgi/access/cli?aud=${AUD}&edge_token_transfer=true` +
      `&redirect_url=${redirect}&send_org_token=true&token=${key}`;
    writePrivate(`${appToken}.url`, link);
    process.stderr.write(
      `Please open the following URL and log in with your Cloudflare account:\n\n${link}\n\n` +
        "Leave cloudflared running to download the token automatically.\n",
    );
    const deadline = Date.now() + SIGN_IN_WAIT_MS;
    let said = Date.now();
    const poll = setInterval(() => {
      const opened = existsSync(join(state, "opened")) ? readFileSync(join(state, "opened"), "utf8") : "";
      if (opened.includes(`token=${key}`)) {
        clearInterval(poll);
        writePrivate(organizationToken, jwt(now() + 3600));
        writePrivate(appToken, jwt(now() + 3600));
        resolve(true);
      } else if (Date.now() > deadline) {
        clearInterval(poll);
        say(
          "ERR",
          `failed to connect to origin error="failed to run transfer service: Failed to fetch resource" originURL=https://${hostname}`,
        );
        signIn = null;
        resolve(false);
      } else if (Date.now() - said >= 1000) {
        say("INF", "Waiting for login...");
        said = Date.now();
      }
    }, 50);
  });
  return signIn;
}

async function hasToken(): Promise<boolean> {
  if (valid(appToken)) return true;
  if (valid(organizationToken)) {
    writePrivate(appToken, jwt(now() + 3600));
    return true;
  }
  return transfer();
}

function routes(): Record<string, number> {
  try {
    const all = JSON.parse(readFileSync(join(state, "routes.json"), "utf8")) as Record<
      string,
      Record<string, number>
    >;
    return all[hostname] ?? {};
  } catch {
    return {};
  }
}

/** Reads exactly `count` bytes, or null at the end of the stream. */
function reader(socket: Socket) {
  let buffered = Buffer.alloc(0);
  let waiting: { count: number; resolve: (data: Buffer | null) => void } | null = null;
  let ended = false;
  const settle = () => {
    if (!waiting) return;
    if (buffered.length >= waiting.count) {
      const data = buffered.subarray(0, waiting.count);
      buffered = buffered.subarray(waiting.count);
      const { resolve } = waiting;
      waiting = null;
      resolve(data);
    } else if (ended) {
      const { resolve } = waiting;
      waiting = null;
      resolve(null);
    }
  };
  const onData = (chunk: Buffer) => {
    buffered = Buffer.concat([buffered, chunk]);
    settle();
  };
  socket.on("data", onData);
  const onEnd = () => {
    ended = true;
    settle();
  };
  socket.on("end", onEnd);
  socket.on("close", onEnd);
  return {
    read: (count: number) =>
      new Promise<Buffer | null>((resolve) => {
        waiting = { count, resolve };
        settle();
      }),
    /** Stops reading and hands back what was read too far. */
    release: () => {
      socket.off("data", onData);
      return buffered;
    },
  };
}

async function serve(socket: Socket) {
  socket.on("error", () => {});
  const origin = `originURL=https://${hostname}`;
  if (existsSync(join(state, `offline-${hostname}`))) {
    say("ERR", `failed to connect to origin error="dial tcp: lookup ${hostname}: no such host" ${origin}`);
    socket.destroy();
    return;
  }
  const input = reader(socket);
  if (!(await hasToken())) {
    socket.destroy();
    return;
  }
  const greeting = await input.read(2);
  if (greeting?.[0] !== 5) {
    socket.destroy();
    return;
  }
  const methods = await input.read(greeting[1]);
  if (!methods) {
    socket.destroy();
    return;
  }
  socket.write(Buffer.from([5, 0]));

  const head = await input.read(4);
  if (!head) {
    socket.end();
    return;
  }
  let name: string;
  if (head[3] === 3) {
    const length = await input.read(1);
    const host = length && (await input.read(length[0]));
    if (!host) {
      socket.destroy();
      return;
    }
    name = host.toString();
  } else if (head[3] === 1) {
    const address = await input.read(4);
    if (!address) {
      socket.destroy();
      return;
    }
    name = [...address].join(".");
  } else {
    socket.destroy();
    return;
  }
  const portBytes = await input.read(2);
  if (!portBytes) {
    socket.destroy();
    return;
  }
  const destination = `${name}:${portBytes.readUInt16BE(0)}`;
  const target = routes()[destination];
  const reply = (code: number) => Buffer.from([5, code, 0, 1, 0, 0, 0, 0, 0, 0]);
  if (head[1] !== 1 || target === undefined) {
    say("ERR", `fake: no route to ${destination} through ${hostname}`);
    socket.end(reply(4));
    return;
  }
  const upstream = connect(target, "127.0.0.1");
  upstream.on("error", () => socket.destroy());
  upstream.once("connect", () => {
    socket.write(reply(0));
    const rest = input.release();
    if (rest.length > 0) upstream.write(rest);
    socket.pipe(upstream);
    upstream.pipe(socket);
  });
}

appendFileSync(join(state, "started"), `${process.pid} ${hostname}\n`);
say("INF", `Start Websocket listener host=${url}`);
const [host, port] = url.split(":");
const server = createServer((socket) => void serve(socket));
server.on("error", (error: NodeJS.ErrnoException) => {
  const message =
    error.code === "EADDRINUSE"
      ? `failed to start forwarding server: listen tcp ${url}: bind: address already in use`
      : `failed to start forwarding server: ${error.message}`;
  say("ERR", `Error on Websocket listener error="${message}"`);
  process.stderr.write(`${message}\n`);
  process.exit(1);
});
server.listen(Number(port), host);
process.on("SIGTERM", () => process.exit(0));
