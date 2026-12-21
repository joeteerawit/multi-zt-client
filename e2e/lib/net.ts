/** Ports, small servers, and a client that goes through a SOCKS5 proxy, as a browser does. */
import { createServer as createHttpServer } from "node:http";
import { connect, createServer, type Server, type Socket } from "node:net";
import { runInNewContext } from "node:vm";

let next = 0;

/**
 * A free loopback port for the app to listen on, given out once, as `Fixture::port` in the
 * Rust tests does: below 49152, where macOS takes ports for outgoing connections, in a block
 * of its own per test process, and checked by connecting, not by listening, so a program
 * starting right then cannot be holding it for a moment.
 */
export async function freePort(): Promise<number> {
  const first = 30_000 + (process.pid % 29) * 600;
  for (;;) {
    const port = first + next++;
    if (!(await answers(port))) return port;
  }
}

/** Whether something accepts connections on the port. */
export function answers(port: number): Promise<boolean> {
  return new Promise((resolve) => {
    const socket = connect(port, "127.0.0.1");
    socket.once("connect", () => {
      socket.destroy();
      resolve(true);
    });
    socket.once("error", () => resolve(false));
  });
}

export interface Running {
  port: number;
  close(): Promise<void>;
}

function close(server: Server): Promise<void> {
  return new Promise((done) => {
    server.close(() => done());
    (server as Server & { closeAllConnections?: () => void }).closeAllConnections?.();
  });
}

function listening(server: Server): Promise<Running> {
  return new Promise((resolve, reject) => {
    server.once("error", reject);
    // Port 0: the system picks one and the server holds it from the start.
    server.listen(0, "127.0.0.1", () => {
      const address = server.address();
      if (address === null || typeof address === "string") throw new Error("no port");
      resolve({ port: address.port, close: () => close(server) });
    });
  });
}

/** A web server behind a tunnel: answers every request with `body`. */
export function webServer(body: string): Promise<Running> {
  return listening(
    createHttpServer((_, response) => {
      response.writeHead(200, { "Content-Type": "text/plain", Connection: "close" });
      response.end(body);
    }) as unknown as Server,
  );
}

/** Serves fixed files by path, as GitHub serves a release; anything else is 404. */
export function fileServer(files: () => Record<string, Buffer | string>): Promise<Running> {
  return listening(
    createHttpServer((request, response) => {
      const file = files()[new URL(request.url ?? "/", "http://localhost").pathname];
      if (file === undefined) {
        response.writeHead(404).end();
        return;
      }
      response.writeHead(200, { "Content-Length": Buffer.byteLength(file), Connection: "close" });
      response.end(file);
    }) as unknown as Server,
  );
}

/** A database behind a tunnel: answers each line with `<name>: <line>`. */
export function echoServer(name: string): Promise<Running> {
  const sockets = new Set<Socket>();
  const server = createServer((socket) => {
    sockets.add(socket);
    socket.on("close", () => sockets.delete(socket));
    socket.on("error", () => {});
    socket.on("data", (data) => socket.write(`${name}: ${data.toString()}`));
  });
  return listening(server).then((running) => ({
    ...running,
    close: () => {
      for (const socket of sockets) socket.destroy();
      return running.close();
    },
  }));
}

/** Sends `request` and reads until the far side closes. */
function exchange(socket: Socket, request: Buffer | string): Promise<string> {
  return new Promise((resolve, reject) => {
    const chunks: Buffer[] = [];
    socket.on("data", (chunk: Buffer) => chunks.push(chunk));
    socket.once("error", reject);
    socket.once("close", () => resolve(Buffer.concat(chunks).toString()));
    socket.write(request);
  });
}

function connected(port: number): Promise<Socket> {
  return new Promise((resolve, reject) => {
    const socket = connect(port, "127.0.0.1");
    socket.setTimeout(30_000, () => socket.destroy(new Error(`no answer on ${port} in 30 s`)));
    socket.once("connect", () => resolve(socket));
    socket.once("error", reject);
  });
}

function read(socket: Socket, count: number): Promise<Buffer> {
  return new Promise((resolve, reject) => {
    let buffered = Buffer.alloc(0);
    const onData = (chunk: Buffer) => {
      buffered = Buffer.concat([buffered, chunk]);
      if (buffered.length >= count) {
        socket.off("data", onData);
        if (buffered.length > count) socket.unshift(buffered.subarray(count));
        resolve(buffered.subarray(0, count));
      }
    };
    socket.on("data", onData);
    socket.once("close", () => reject(new Error("closed during the SOCKS5 handshake")));
  });
}

/** A connection to `host:port` through the SOCKS5 proxy on `proxyPort`, by name. */
export async function throughSocks(proxyPort: number, host: string, port: number): Promise<Socket> {
  const socket = await connected(proxyPort);
  try {
    return await handshake(socket, host, port);
  } catch (error) {
    // Closed here, so no half-closed connection outlives the proxy on its port.
    socket.destroy();
    throw error;
  }
}

async function handshake(socket: Socket, host: string, port: number): Promise<Socket> {
  socket.write(Buffer.from([5, 1, 0]));
  const choice = await read(socket, 2);
  if (choice[0] !== 5 || choice[1] !== 0) throw new Error(`SOCKS5 refused: ${[...choice]}`);
  const name = Buffer.from(host);
  const portBytes = Buffer.alloc(2);
  portBytes.writeUInt16BE(port);
  socket.write(Buffer.concat([Buffer.from([5, 1, 0, 3, name.length]), name, portBytes]));
  const reply = await read(socket, 10);
  if (reply[1] !== 0) throw new Error(`SOCKS5 CONNECT to ${host}:${port} failed with ${reply[1]}`);
  return socket;
}

/** The body of `http://<host>/` fetched through the SOCKS5 proxy on `proxyPort`. */
export async function httpThroughSocks(proxyPort: number, host: string): Promise<string> {
  const socket = await throughSocks(proxyPort, host, 80);
  const response = await exchange(socket, `GET / HTTP/1.0\r\nHost: ${host}\r\n\r\n`);
  return response.split("\r\n\r\n").slice(1).join("\r\n\r\n");
}

/** Sends one line to `127.0.0.1:port` and returns the first answer. */
export async function talk(port: number, line: string): Promise<string> {
  const socket = await connected(port);
  return new Promise((resolve, reject) => {
    socket.once("data", (data) => {
      socket.destroy();
      resolve(data.toString());
    });
    socket.once("error", reject);
    socket.once("close", () => reject(new Error(`127.0.0.1:${port} closed without an answer`)));
    socket.write(line);
  });
}

/** What the PAC file at `url` answers for `http://<host>/`, run as macOS runs it. */
export async function proxyFor(pacUrl: string, host: string): Promise<string> {
  const response = await fetch(pacUrl, { signal: AbortSignal.timeout(30_000) });
  if (!response.ok) throw new Error(`${pacUrl} answered ${response.status}`);
  const pac = await response.text();
  const call = `FindProxyForURL(${JSON.stringify("http://" + host + "/")}, ${JSON.stringify(host)})`;
  // The app under test made this file, and a PAC file is a script: running it is the test.
  return runInNewContext(`${pac}\n;${call}`, {}, { timeout: 1000 }) as string; // NOSONAR
}

/** The SOCKS port a PAC answer such as `SOCKS5 127.0.0.1:41001; SOCKS 127.0.0.1:41001` names. */
export function socksPort(answer: string): number {
  const match = /^SOCKS5 127\.0\.0\.1:(\d+);/.exec(answer);
  if (!match) throw new Error(`not a SOCKS5 answer: ${answer}`);
  return Number(match[1]);
}
