/**
 * Finding things in the app's windows as a person does: by role and by the name a screen
 * reader would read, never by class names or internals.
 */
import type { Element, Session } from "./webdriver.ts";
import { until } from "./wait.ts";

/** Runs in the page: the visible elements with this role and accessible name. */
const FIND = String.raw`
const [role, name, scopeRole, scopeName] = arguments;
const text = (el) => (el.textContent || "").replace(/\s+/g, " ").trim();
const nameOf = (el) => {
  if (el.getAttribute("aria-label")) return el.getAttribute("aria-label");
  const by = el.getAttribute("aria-labelledby");
  if (by) return by.split(" ").map((id) => text(document.getElementById(id) || {})).join(" ");
  if (el.id) {
    const label = document.querySelector('label[for="' + el.id + '"]');
    if (label) return text(label);
  }
  const wrapping = el.closest("label");
  if (wrapping && el.matches("input")) return text(wrapping);
  return text(el);
};
const SELECTORS = {
  button: 'button:not([role]), [role="button"]',
  switch: '[role="switch"]',
  textbox: 'input[type="text"], textarea',
  radio: 'input[type="radio"]',
  dialog: '[role="dialog"]',
  heading: "h1, h2, h3",
  title: "h1",
  alert: '[role="alert"]',
  status: '[role="status"]',
  region: "section[aria-label]",
};
const visible = (el) => el.getClientRects().length > 0 && !el.closest("[inert]");
const all = (root, r) => [...root.querySelectorAll(SELECTORS[r])].filter(visible);
const named = (el, wanted) =>
  wanted === null || (typeof wanted === "string" ? nameOf(el) === wanted : nameOf(el).startsWith(wanted.prefix));
let root = document;
if (scopeRole === "group") {
  // The rows under a group's heading, as in a sheet: the section the heading starts.
  const heading = all(document, "heading").find((el) => el.tagName === "H2" && text(el) === scopeName);
  root = heading && heading.closest("section");
  if (!root) return [];
} else if (scopeRole) {
  root = all(document, scopeRole).find((el) => named(el, scopeName));
  if (!root) return [];
}
const path = (el) => {
  const steps = [];
  for (; el && el !== document.documentElement; el = el.parentElement) {
    steps.unshift(el.tagName.toLowerCase() + ":nth-child(" + ([...el.parentElement.children].indexOf(el) + 1) + ")");
  }
  return "html > " + steps.join(" > ");
};
return all(root, role).filter((el) => named(el, name)).map(path);
`;

export type Role =
  | "button"
  | "switch"
  | "textbox"
  | "radio"
  | "dialog"
  | "heading"
  | "title"
  | "alert"
  | "status"
  | "region";

/** An exact accessible name, or the start of one, as a sidebar row "Acme" with its status. */
export type Name = string | { prefix: string };

/** Where to look: inside an element with this role and name, or under a group's heading. */
export interface Scope {
  role: Role | "group";
  name: Name;
}

const show = (name: Name) => (typeof name === "string" ? `"${name}"` : `"${name.prefix}…"`);

export class Page {
  readonly session: Session;
  constructor(session: Session) {
    this.session = session;
  }

  /** The elements, as CSS paths from the root, which stay right until the page changes. */
  findAll(role: Role, name: Name | null, scope?: Scope): Promise<string[]> {
    return this.session.execute<string[]>(FIND, [role, name, scope?.role ?? null, scope?.name ?? null]);
  }

  /** Waits for exactly one such element. */
  async find(role: Role, name: Name, scope?: Scope): Promise<Element> {
    const where = scope ? ` in ${scope.role} ${show(scope.name)}` : "";
    return until(`${role} ${show(name)}${where}`, async () => {
      const found = await this.findAll(role, name, scope);
      if (found.length > 1) throw new Error(`${found.length} of them`);
      return found.length === 1 ? this.session.element(found[0]) : null;
    });
  }

  async gone(role: Role, name: Name, scope?: Scope) {
    await until(`${role} ${show(name)} to go`, async () => (await this.findAll(role, name, scope)).length === 0);
  }

  async click(role: Role, name: Name, scope?: Scope) {
    await this.session.click(await this.find(role, name, scope));
  }

  /**
   * Types `text` over what the field labelled `label` holds: Command-A, then the text, as a
   * person does. (WebDriver's Clear empties the field without the input event React
   * listens for, so React would put the old value back.)
   */
  async fill(label: string, text: string, scope?: Scope) {
    const field = await this.find("textbox", label, scope);
    const META = "\uE03D";
    const RELEASE = "\uE000";
    const BACKSPACE = "\uE003";
    await this.session.type(field, `${META}a${RELEASE}${text === "" ? BACKSPACE : text}`);
    await until(`"${label}" to hold what was typed`, async () => (await this.value(label, scope)) === text);
  }

  attribute(element: Element, name: string): Promise<string | null> {
    return this.session.attribute(element, name);
  }

  /** What the field labelled `label` holds. */
  async value(label: string, scope?: Scope): Promise<string> {
    return String(await this.session.property(await this.find("textbox", label, scope), "value"));
  }

  async enabled(role: Role, name: Name, scope?: Scope): Promise<boolean> {
    return this.session.enabled(await this.find(role, name, scope));
  }

  /** Whether the switch is on. */
  async isOn(name: string): Promise<boolean> {
    return (await this.attribute(await this.find("switch", name), "aria-checked")) === "true";
  }

  /** The text a person sees in the window. */
  text(): Promise<string> {
    return this.session.execute<string>("return document.body.innerText");
  }

  async waitForText(text: string, what = `"${text}" on the screen`) {
    await until(what, async () => (await this.text()).includes(text));
  }

  async waitForTextGone(text: string) {
    await until(`"${text}" to go`, async () => !(await this.text()).includes(text));
  }
}
