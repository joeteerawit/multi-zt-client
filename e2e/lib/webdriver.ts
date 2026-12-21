/**
 * A small W3C WebDriver client for the server the e2e build embeds
 * (tauri-plugin-wdio-webdriver). Clicks and keys are events in the page: no mouse moves and
 * no key goes to another app.
 */

const ELEMENT = "element-6066-11e4-a52e-4f735466cecf";

export interface Element {
  [ELEMENT]: string;
}

export class WebDriverError extends Error {
  readonly error: string;
  constructor(error: string, message: string) {
    super(`${error}: ${message}`);
    this.error = error;
  }
}

async function request(url: string, method: string, body?: unknown): Promise<unknown> {
  const response = await fetch(url, {
    method,
    headers: body === undefined ? {} : { "Content-Type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
    signal: AbortSignal.timeout(120_000),
  });
  const json = (await response.json()) as { value: unknown };
  const value = json.value as { error?: string; message?: string } | null;
  if (!response.ok || (value && typeof value === "object" && "error" in value && value.error)) {
    throw new WebDriverError(value?.error ?? String(response.status), value?.message ?? "");
  }
  return json.value;
}

/** Whether the server answers and has a webview ready. */
export async function ready(port: number): Promise<boolean> {
  try {
    const value = (await request(`http://127.0.0.1:${port}/status`, "GET")) as { ready: boolean };
    return value.ready;
  } catch {
    return false;
  }
}

export class Session {
  private readonly base: string;
  readonly id: string;
  private constructor(base: string, id: string) {
    this.base = base;
    this.id = id;
  }

  static async start(port: number): Promise<Session> {
    const base = `http://127.0.0.1:${port}`;
    const value = (await request(`${base}/session`, "POST", {
      capabilities: { alwaysMatch: {} },
    })) as { sessionId: string };
    const session = new Session(base, value.sessionId);
    // A script in a webview that has just loaded sometimes gets no answer until its timeout
    // (30 s by default). Every query here is retried until its condition holds, so a short
    // limit only makes such a retry come sooner.
    await session.command("POST", "/timeouts", { script: 5_000 });
    return session;
  }

  private command(method: string, path: string, body?: unknown) {
    return request(`${this.base}/session/${this.id}${path}`, method, body);
  }

  windows(): Promise<string[]> {
    return this.command("GET", "/window/handles") as Promise<string[]>;
  }

  async switchTo(handle: string) {
    await this.command("POST", "/window", { handle });
  }

  /** Runs `script` (a function body) in the page with `args`. */
  execute<T>(script: string, args: unknown[] = []): Promise<T> {
    return this.command("POST", "/execute/sync", { script, args }) as Promise<T>;
  }

  element(css: string): Promise<Element> {
    return this.command("POST", "/element", { using: "css selector", value: css }) as Promise<Element>;
  }

  async click(element: Element) {
    await this.command("POST", `/element/${element[ELEMENT]}/click`, {});
  }

  attribute(element: Element, name: string): Promise<string | null> {
    return this.command("GET", `/element/${element[ELEMENT]}/attribute/${name}`) as Promise<string | null>;
  }

  property(element: Element, name: string): Promise<unknown> {
    return this.command("GET", `/element/${element[ELEMENT]}/property/${name}`);
  }

  enabled(element: Element): Promise<boolean> {
    return this.command("GET", `/element/${element[ELEMENT]}/enabled`) as Promise<boolean>;
  }

  async clear(element: Element) {
    await this.command("POST", `/element/${element[ELEMENT]}/clear`, {});
  }

  async type(element: Element, text: string) {
    await this.command("POST", `/element/${element[ELEMENT]}/value`, { text });
  }

  /** The visible part of the current window's webview, as PNG. */
  async screenshot(): Promise<Buffer> {
    const base64 = (await this.command("GET", "/screenshot")) as string;
    return Buffer.from(base64, "base64");
  }

  async end() {
    await this.command("DELETE", "");
  }
}
