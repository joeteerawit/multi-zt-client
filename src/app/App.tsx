/** The Overview window with no organizations added yet. */
export function App() {
  return (
    <div className="window">
      <nav className="sidebar" aria-label="Main">
        <div className="sidebar-titlebar" data-tauri-drag-region />
        <ul className="sidebar-list">
          <li>
            <span className="sidebar-row" aria-current="page">
              <span className="sidebar-icon">
                <OverviewIcon />
              </span>
              Overview
            </span>
          </li>
        </ul>
      </nav>
      <div className="content">
        <header className="toolbar" data-tauri-drag-region>
          <h1 className="toolbar-title" data-tauri-drag-region>
            Overview
          </h1>
        </header>
        <main className="empty">
          <h2 className="empty-title">No organizations yet</h2>
          <p className="empty-detail">Organizations you add appear here.</p>
        </main>
      </div>
    </div>
  );
}

/** Decorative: the row next to it carries the text label. */
function OverviewIcon() {
  return (
    <svg
      aria-hidden="true"
      width="16"
      height="16"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.8"
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      <rect x="4" y="4" width="7" height="7" rx="1.5" />
      <rect x="13" y="4" width="7" height="7" rx="1.5" />
      <rect x="4" y="13" width="7" height="7" rx="1.5" />
      <rect x="13" y="13" width="7" height="7" rx="1.5" />
    </svg>
  );
}
