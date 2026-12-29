import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { AutomaticProxy } from "../automaticProxy";
import type { ConnectionDraft } from "../connection";
import type { Organization, OrganizationDraft } from "../organization";
import type { Service } from "../service";
import type { Update } from "../update";

/** What the window and the menu bar show, as the app sends it. */
export interface View {
  organizations: Organization[];
  storageProblem: string | null;
  automaticProxy: AutomaticProxy;
  update: Update;
}

export type Field =
  | "organizationName"
  | "connectionName"
  | "hostname"
  | "localPort"
  | "addressPatterns"
  | "services"
  | "profile"
  | "serviceName"
  | "serviceGroup"
  | "url"
  | "host"
  | "port";

export interface Problem {
  field: Field;
  message: string;
}

/** Why the app refused a command: one message, or problems under their fields. */
export interface Refusal {
  message: string | null;
  problems: Problem[];
}

export function asRefusal(error: unknown): Refusal {
  if (typeof error === "object" && error !== null && "problems" in error) {
    return error as Refusal;
  }
  return { message: String(error), problems: [] };
}

export interface Settings {
  openAtLogin: boolean;
  appVersion: string;
  cloudflaredVersion: string;
}

export interface Imported {
  organization: OrganizationDraft | null;
  /** The id of the Organization with the same name, which the Profile would replace. */
  replaces: string | null;
  problems: Problem[];
}

export const backend = {
  view: () => invoke<View>("get_view"),
  suggestPort: () => invoke<number>("suggest_port"),
  addOrganization: (organization: OrganizationDraft) =>
    invoke<string>("add_organization", { organization }),
  renameOrganization: (organizationId: string, name: string) =>
    invoke<void>("rename_organization", { organizationId, name }),
  replaceOrganization: (organizationId: string, organization: OrganizationDraft) =>
    invoke<void>("replace_organization", { organizationId, organization }),
  removeOrganization: (organizationId: string) =>
    invoke<void>("remove_organization", { organizationId }),
  addConnection: (organizationId: string, connection: ConnectionDraft) =>
    invoke<string>("add_connection", { organizationId, connection }),
  updateConnection: (organizationId: string, connectionId: string, connection: ConnectionDraft) =>
    invoke<void>("update_connection", { organizationId, connectionId, connection }),
  removeConnection: (organizationId: string, connectionId: string) =>
    invoke<void>("remove_connection", { organizationId, connectionId }),
  setConnectionOn: (connectionId: string, on: boolean) =>
    invoke<void>("set_connection_on", { connectionId, on }),
  addService: (connectionId: string, service: Service) =>
    invoke<void>("add_service", { connectionId, service }),
  /** `index` and `name` say which Service, as the window saw it. */
  updateService: (connectionId: string, index: number, name: string, service: Service) =>
    invoke<void>("update_service", { connectionId, index, name, service }),
  removeService: (connectionId: string, index: number, name: string) =>
    invoke<void>("remove_service", { connectionId, index, name }),
  openService: (connectionId: string, index: number, name: string) =>
    invoke<void>("open_service", { connectionId, index, name }),
  copyService: (connectionId: string, index: number, name: string) =>
    invoke<void>("copy_service", { connectionId, index, name }),
  setAutomaticProxy: (enabled: boolean) => invoke<void>("set_automatic_proxy", { enabled }),
  signIn: (organizationId: string, connectionId?: string) =>
    invoke<void>("sign_in", { organizationId, connectionId: connectionId ?? null }),
  cancelSignIn: (organizationId: string) => invoke<void>("cancel_sign_in", { organizationId }),
  signOut: (organizationId: string) => invoke<void>("sign_out", { organizationId }),
  importProfile: () => invoke<Imported | null>("import_profile"),
  settings: () => invoke<Settings>("get_settings"),
  setOpenAtLogin: (enabled: boolean) => invoke<void>("set_open_at_login", { enabled }),
  showLogs: () => invoke<void>("show_logs"),
  setAutomaticUpdateCheck: (enabled: boolean) =>
    invoke<void>("set_automatic_update_check", { enabled }),
  checkForUpdates: () => invoke<void>("check_for_updates"),
  /** Installs the downloaded update; if that worked, the app restarts as the new version. */
  restartToUpdate: () => invoke<void>("restart_to_update"),
  /** From the menu bar popover: the window shows the update before it is installed. */
  reviewUpdate: () => invoke<void>("review_update"),
  showMainWindow: () => invoke<void>("show_main_window"),
  fitMenu: (height: number) => invoke<void>("fit_menu", { height }),
  reduceTransparency: () => invoke<boolean>("reduce_transparency"),
  quit: () => invoke<void>("quit"),
};

/** The current View, kept up to date by the app's `view` events. */
export function useView(): View | null {
  const [view, setView] = useState<View | null>(null);
  useEffect(() => {
    let live = true;
    const stop = listen<View>("view", (event) => live && setView(event.payload));
    backend.view().then((first) => live && setView(first));
    return () => {
      live = false;
      stop.then((unlisten) => unlisten());
    };
  }, []);
  return view;
}

/**
 * Follows the Mac's Reduce Transparency setting. WebKit has no media query for it, so the app
 * sends it, and `theme.css` reads the attribute.
 */
export function useReduceTransparency() {
  useEffect(() => {
    const apply = (reduce: boolean) => {
      document.documentElement.dataset.reduceTransparency = String(reduce);
    };
    backend.reduceTransparency().then(apply);
    const stop = listen<boolean>("reduce-transparency", (event) => apply(event.payload));
    return () => {
      stop.then((unlisten) => unlisten());
    };
  }, []);
}
