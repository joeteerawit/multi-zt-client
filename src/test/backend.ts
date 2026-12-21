/**
 * A stand-in for the app behind the window: Tauri's IPC mocks answer every command, record
 * what the window sent, and send `view` events as the app does.
 */
import { act } from "@testing-library/react";
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { emit } from "@tauri-apps/api/event";
import type { Refusal, Settings, View } from "../app/backend";
import type { Connection } from "../connection";
import type { Organization } from "../organization";
import type { Update } from "../update";

export function connection(change: Partial<Connection> = {}): Connection {
  return {
    id: "c-nonprod",
    name: "Nonprod",
    hostname: "connect.acme.example",
    localPort: 41001,
    addressPatterns: ["*.internal.acme.example"],
    services: [],
    serviceProblems: [],
    on: false,
    state: "off",
    reason: null,
    needsSignIn: false,
    ...change,
  };
}

export function organization(change: Partial<Organization> = {}): Organization {
  return {
    id: "o-acme",
    name: "Acme",
    session: "active",
    expiresAt: null,
    email: "sam@acme.example",
    organizationToken: true,
    signInConnectionId: null,
    signInLinkOpened: false,
    signInError: null,
    connections: [connection()],
    ...change,
  };
}

export function update(change: Partial<Update> = {}): Update {
  return {
    automatic: true,
    activity: "idle",
    ready: null,
    result: null,
    blocked: null,
    misplaced: false,
    ...change,
  };
}

export function view(change: Partial<View> = {}): View {
  return {
    organizations: [],
    storageProblem: null,
    automaticProxy: { setting: true, active: false, problem: null, ask: false },
    update: update(),
    ...change,
  };
}

export const SETTINGS: Settings = {
  openAtLogin: false,
  appVersion: "0.1.1",
  cloudflaredVersion: "2026.12.2",
};

export interface Call {
  command: string;
  args: Record<string, unknown>;
}

type Handler = (args: Record<string, unknown>) => unknown;

/** A refusal with problems under fields, as the app sends it. */
export function refusal(problems: Refusal["problems"], message: string | null = null): Refusal {
  return { message, problems };
}

/**
 * Starts the fake app with `first` as its View. `handlers` answer commands; a handler that
 * throws makes the command fail with that value, as a refusal from the app does.
 */
export function fakeApp(first: View, handlers: Record<string, Handler> = {}, window = "main") {
  let current = first;
  const calls: Call[] = [];
  const defaults: Record<string, Handler> = {
    get_view: () => current,
    suggest_port: () => 41002,
    get_settings: () => SETTINGS,
    reduce_transparency: () => false,
  };
  mockWindows(window);
  mockIPC(
    (command, args) => {
      calls.push({ command, args: (args ?? {}) as Record<string, unknown> });
      const handler = handlers[command] ?? defaults[command];
      return handler ? handler((args ?? {}) as Record<string, unknown>) : null;
    },
    { shouldMockEvents: true },
  );
  return {
    calls,
    /** The arguments of each call of `command`, in order. */
    sent(command: string): Record<string, unknown>[] {
      return calls.filter((call) => call.command === command).map((call) => call.args);
    },
    /** Commands that change something, so a test can say that nothing changed. */
    changes(): Call[] {
      const reads = new Set(["get_view", "suggest_port", "get_settings", "reduce_transparency", "fit_menu"]);
      return calls.filter((call) => !reads.has(call.command));
    },
    /** The app sends a new View, as after every change. */
    async send(next: View) {
      current = next;
      await act(() => emit("view", next));
    },
    async sendEvent(event: string, payload?: unknown) {
      await act(() => emit(event, payload));
    },
  };
}
