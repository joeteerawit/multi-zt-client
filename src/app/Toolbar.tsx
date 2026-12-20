import type { ReactNode } from "react";

/** The toolbar across the content: a title, an optional subtitle, and glass buttons. */
export function Toolbar({
  title,
  subtitle,
  children,
}: {
  title: string;
  subtitle?: string;
  children?: ReactNode;
}) {
  return (
    <header className="toolbar" data-tauri-drag-region>
      <div className="toolbar-heading" data-tauri-drag-region>
        <h1 className="toolbar-title" data-tauri-drag-region>
          {title}
        </h1>
        {subtitle && (
          <p className="toolbar-subtitle" data-tauri-drag-region>
            {subtitle}
          </p>
        )}
      </div>
      {children && (
        <div role="toolbar" aria-label="Window actions" className="toolbar-actions">
          {children}
        </div>
      )}
    </header>
  );
}

/** A group of toolbar buttons on one piece of glass. */
export function ToolGroup({ children }: { children: ReactNode }) {
  return <div className="glass tool-group">{children}</div>;
}

/** A toolbar button. An icon-only button needs `label`, which is its accessible name. */
export function ToolButton({
  label,
  icon,
  text,
  onClick,
}: {
  label?: string;
  icon?: ReactNode;
  text?: string;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      className={icon ? "tool tool-icon" : "tool"}
      aria-label={icon ? label : undefined}
      title={icon ? label : undefined}
      onClick={onClick}
    >
      {icon ?? text}
    </button>
  );
}
