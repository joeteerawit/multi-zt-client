import { useCallback, useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { useView, type View } from "./backend";
import { ReportContext } from "./report";
import { Settings } from "./Settings";
import { OrganizationIcon, OverviewIcon, SettingsIcon } from "./icons";
import { sidebarStatus } from "../organization";
import { Overview } from "../organization/Overview";
import { OrganizationPage } from "../organization/OrganizationPage";
import { OrganizationSheet } from "../organization/OrganizationSheet";
import { ConnectionSheet } from "../connection/ConnectionSheet";
import { ServiceSheet } from "../service/ServiceSheet";
import { AutomaticProxyQuestion } from "../automaticProxy/AutomaticProxyQuestion";
import { UpdateSheet } from "../update/UpdateSheet";

type Page = { kind: "overview" } | { kind: "organization"; id: string } | { kind: "settings" };

type SheetState =
  | { kind: "addOrganization" }
  | { kind: "editOrganization"; id: string }
  | { kind: "addConnection"; organizationId: string }
  | { kind: "editConnection"; organizationId: string; connectionId: string }
  | { kind: "addService"; connectionId: string }
  | { kind: "editService"; connectionId: string; index: number; name: string }
  | { kind: "update" };

/** The main window: sidebar, toolbar, content, and the sheets over it. */
export function App() {
  const view = useView();
  const [page, setPage] = useState<Page>({ kind: "overview" });
  const [sheet, setSheet] = useState<SheetState | null>(null);
  const [report, setReport] = useState<string | null>(null);
  const showReport = useCallback((message: string) => setReport(message), []);
  // A proxy problem stays until it changes or the person dismisses it.
  const [dismissed, setDismissed] = useState<string | null>(null);
  const [moveDismissed, setMoveDismissed] = useState(false);
  const reviewUpdate = useCallback(
    () => setSheet((open) => open ?? { kind: "update" }),
    [],
  );
  // Restart to Update in the menu bar popover opens the window with the update's notes.
  useEffect(() => {
    const stop = listen("review-update", reviewUpdate);
    return () => {
      stop.then((unlisten) => unlisten());
    };
  }, [reviewUpdate]);

  if (!view) return null;
  const organization =
    page.kind === "organization" ? view.organizations.find((o) => o.id === page.id) : undefined;
  // A removed Organization falls back to the Overview.
  const shown: Page = page.kind === "organization" && !organization ? { kind: "overview" } : page;

  return (
    <ReportContext.Provider value={showReport}>
      <div className="window">
        <Sidebar view={view} page={shown} onSelect={setPage} />
        <div className="content">
          {report && (
            <div className="report" role="alert">
              <span>{report}</span>
              <button type="button" className="push" onClick={() => setReport(null)}>
                OK
              </button>
            </div>
          )}
          {view.storageProblem && (
            <p className="report" role="alert">
              {view.storageProblem}
            </p>
          )}
          {view.automaticProxy.problem && view.automaticProxy.problem !== dismissed && (
            <div className="report" role="alert">
              <span>{view.automaticProxy.problem}</span>
              <button
                type="button"
                className="push"
                onClick={() => setDismissed(view.automaticProxy.problem)}
              >
                OK
              </button>
            </div>
          )}
          {view.update.misplaced && view.update.blocked && !moveDismissed && (
            <div className="report" role="status">
              <span>{view.update.blocked}</span>
              <button type="button" className="push" onClick={() => setMoveDismissed(true)}>
                OK
              </button>
            </div>
          )}
          {shown.kind === "overview" && (
            <Overview
              organizations={view.organizations}
              updateReady={view.update.ready !== null}
              onAdd={() => setSheet({ kind: "addOrganization" })}
              onRestart={reviewUpdate}
            />
          )}
          {shown.kind === "settings" && (
            <Settings
              automaticProxy={view.automaticProxy}
              update={view.update}
              onRestart={reviewUpdate}
            />
          )}
          {organization && (
            <OrganizationPage
              organization={organization}
              onEdit={() => setSheet({ kind: "editOrganization", id: organization.id })}
              onAddConnection={() =>
                setSheet({ kind: "addConnection", organizationId: organization.id })
              }
              onEditConnection={(connection) =>
                setSheet({
                  kind: "editConnection",
                  organizationId: organization.id,
                  connectionId: connection.id,
                })
              }
              onAddService={(connection) =>
                setSheet({ kind: "addService", connectionId: connection.id })
              }
              onEditService={(connection, index) =>
                setSheet({
                  kind: "editService",
                  connectionId: connection.id,
                  index,
                  name: connection.services[index].name,
                })
              }
            />
          )}
        </div>
      </div>
      {sheet ? (
        <SheetHost view={view} sheet={sheet} onClose={() => setSheet(null)} onPage={setPage} />
      ) : (
        view.automaticProxy.ask && <AutomaticProxyQuestion />
      )}
    </ReportContext.Provider>
  );
}

function SheetHost({
  view,
  sheet,
  onClose,
  onPage,
}: {
  view: View;
  sheet: SheetState;
  onClose: () => void;
  onPage: (page: Page) => void;
}) {
  const find = (id: string) => view.organizations.find((o) => o.id === id);
  const findConnection = (id: string) =>
    view.organizations.flatMap((o) => o.connections).find((c) => c.id === id);
  switch (sheet.kind) {
    case "addOrganization":
      return (
        <OrganizationSheet
          onClose={onClose}
          onAdded={(id) => {
            onClose();
            onPage({ kind: "organization", id });
          }}
          onRemoved={onClose}
        />
      );
    case "editOrganization": {
      const organization = find(sheet.id);
      if (!organization) return null;
      return (
        <OrganizationSheet
          organization={organization}
          onClose={onClose}
          onAdded={onClose}
          onRemoved={() => {
            onClose();
            onPage({ kind: "overview" });
          }}
        />
      );
    }
    case "addConnection": {
      const organization = find(sheet.organizationId);
      if (!organization) return null;
      return <ConnectionSheet organization={organization} onClose={onClose} />;
    }
    case "editConnection": {
      const organization = find(sheet.organizationId);
      const connection = organization?.connections.find((c) => c.id === sheet.connectionId);
      if (!organization || !connection) return null;
      return (
        <ConnectionSheet organization={organization} connection={connection} onClose={onClose} />
      );
    }
    case "addService": {
      const found = findConnection(sheet.connectionId);
      if (!found) return null;
      return <ServiceSheet connection={found} onClose={onClose} />;
    }
    case "update":
      // Gone if it was installed or replaced meanwhile.
      if (!view.update.ready) return null;
      return <UpdateSheet ready={view.update.ready} onClose={onClose} />;
    case "editService": {
      const found = findConnection(sheet.connectionId);
      // Changed meanwhile: nothing to edit.
      if (!found || found.services[sheet.index]?.name !== sheet.name) return null;
      return <ServiceSheet connection={found} index={sheet.index} onClose={onClose} />;
    }
  }
}

function Sidebar({
  view,
  page,
  onSelect,
}: {
  view: View;
  page: Page;
  onSelect: (page: Page) => void;
}) {
  const current = (match: boolean) => (match ? ("page" as const) : undefined);
  return (
    <nav className="sidebar" aria-label="Main">
      <div className="sidebar-titlebar" data-tauri-drag-region />
      <ul className="sidebar-list">
        <li>
          <button
            type="button"
            className="sidebar-row"
            aria-current={current(page.kind === "overview")}
            onClick={() => onSelect({ kind: "overview" })}
          >
            <span className="sidebar-icon">
              <OverviewIcon />
            </span>
            Overview
          </button>
        </li>
      </ul>
      {view.organizations.length > 0 && (
        <>
          <h2 className="sidebar-heading">Organizations</h2>
          <ul className="sidebar-list sidebar-organizations">
            {view.organizations.map((organization) => (
              <li key={organization.id}>
                <button
                  type="button"
                  className="sidebar-row"
                  aria-current={current(page.kind === "organization" && page.id === organization.id)}
                  onClick={() => onSelect({ kind: "organization", id: organization.id })}
                >
                  <span className="sidebar-icon">
                    <OrganizationIcon />
                  </span>
                  <span className="sidebar-name">{organization.name}</span>
                  <span className="sidebar-status">{sidebarStatus(organization)}</span>
                </button>
              </li>
            ))}
          </ul>
        </>
      )}
      <ul className="sidebar-list sidebar-bottom">
        <li>
          <button
            type="button"
            className="sidebar-row"
            aria-current={current(page.kind === "settings")}
            onClick={() => onSelect({ kind: "settings" })}
          >
            <span className="sidebar-icon">
              <SettingsIcon />
            </span>
            Settings
          </button>
        </li>
      </ul>
    </nav>
  );
}
