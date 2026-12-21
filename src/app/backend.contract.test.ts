/**
 * The window and the app must not drift apart: every command and argument name the window
 * sends must be one the app's Rust commands take, and every command the app offers must be
 * one the window uses. Read from the sources, with plain patterns.
 */
import { describe, expect, test } from "vitest";
import backendSource from "./backend.ts?raw";
import handlerSource from "../../src-tauri/src/app/mod.rs?raw";
import commandsSource from "../../src-tauri/src/app/commands.rs?raw";
import permissionsSource from "../../src-tauri/build.rs?raw";

type Commands = Map<string, string[]>;

/** `invoke<T>("name", { a, b: x })` in backend.ts: the name and the argument names. */
export function windowCommands(source: string): Commands {
  const commands: Commands = new Map();
  for (const [, name, body] of source.matchAll(/invoke(?:<[^>]*>)?\(\s*"(\w+)"(?:,\s*\{([^}]*)\})?/g)) {
    const args = (body ?? "")
      .split(",")
      .map((part) => part.split(":")[0].trim())
      .filter((part) => part !== "");
    commands.set(name, args.sort());
  }
  return commands;
}

/** Splits on commas outside `<…>` and `(…)`. */
function splitTopLevel(text: string): string[] {
  const parts: string[] = [];
  let depth = 0;
  let current = "";
  for (const char of text) {
    if (char === "<" || char === "(") depth++;
    if (char === ">" || char === ")") depth--;
    if (char === "," && depth === 0) {
      parts.push(current);
      current = "";
    } else {
      current += char;
    }
  }
  parts.push(current);
  return parts.map((part) => part.trim()).filter((part) => part !== "");
}

const camelCase = (name: string) => name.replace(/_([a-z])/g, (_, letter: string) => letter.toUpperCase());

/** What Tauri fills in itself; the window never sends these. */
const INJECTED = /^(State|AppHandle|Window|WebviewWindow|Webview)</;

/** The commands in `generate_handler!`, with the arguments of each `#[tauri::command]`. */
export function appCommands(handlers: string, commands: string): Commands {
  const list = handlers.match(/generate_handler!\[([^\]]*)\]/);
  if (!list) throw new Error("no generate_handler! in src-tauri/src/app/mod.rs");
  const registered = [...list[1].matchAll(/commands::(\w+)/g)].map(([, name]) => name);

  const signatures = new Map<string, string[]>();
  const definition = /#\[tauri::command\]\s*pub\s+(?:async\s+)?fn\s+(\w+)\s*(?:<[^>]*>)?\s*\(([^)]*)\)/g;
  for (const [, name, params] of commands.matchAll(definition)) {
    const args = splitTopLevel(params)
      .map((param) => {
        const [argName, ...type] = param.split(":");
        return { argName: argName.trim(), type: type.join(":").trim() };
      })
      .filter(({ type }) => !INJECTED.test(type))
      .map(({ argName }) => camelCase(argName));
    signatures.set(name, args.sort());
  }

  const result: Commands = new Map();
  for (const name of registered) {
    const args = signatures.get(name);
    if (!args) throw new Error(`${name} is registered but has no #[tauri::command] in commands.rs`);
    result.set(name, args);
  }
  return result;
}

describe("window and app commands", () => {
  const window = windowCommands(backendSource);
  const app = appCommands(handlerSource, commandsSource);

  test("the patterns find the commands", () => {
    expect(window.size).toBeGreaterThan(20);
    expect(window.get("update_service")).toEqual(["connectionId", "index", "name", "service"]);
    expect(app.get("import_profile")).toEqual([]);
  });

  test("every command the window calls exists in the app, with the same argument names", () => {
    const missing = [...window].filter(([name]) => !app.has(name)).map(([name]) => name);
    expect(missing, "commands the app does not have").toEqual([]);
    for (const [name, args] of window) {
      expect(args, `arguments of ${name}`).toEqual(app.get(name));
    }
  });

  test("every command the app offers is used by the window", () => {
    const unused = [...app.keys()].filter((name) => !window.has(name));
    expect(unused, "commands the window does not call").toEqual([]);
  });

  test("every command has a permission the capabilities can grant", () => {
    const list = permissionsSource.match(/const COMMANDS: &\[&str\] = &\[([^\]]*)\]/);
    expect(list, "COMMANDS in src-tauri/build.rs").not.toBeNull();
    const permitted = [...list![1].matchAll(/"(\w+)"/g)].map(([, name]) => name);
    expect(permitted.sort()).toEqual([...app.keys()].sort());
  });
});
