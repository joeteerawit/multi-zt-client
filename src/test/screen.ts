/** Finding things in the window as a person does: by the heading they are under. */
import { screen, within } from "@testing-library/react";

/** The open sheet. */
export function sheet(name?: string | RegExp) {
  return screen.getByRole("dialog", name === undefined ? undefined : { name });
}

/** The part of the window or sheet under the heading `name`. */
export function group(name: string, container: HTMLElement = document.body) {
  const heading = within(container).getByRole("heading", { name });
  const section = heading.closest("section");
  if (!section) throw new Error(`no group under the heading ${name}`);
  return within(section);
}
