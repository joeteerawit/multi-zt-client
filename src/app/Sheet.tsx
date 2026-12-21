import { useEffect, useRef, type FormEvent, type ReactNode } from "react";

/**
 * A sheet over the window. Escape cancels, Return submits the form (the default button),
 * Tab stays inside, and focus goes back where it was when the sheet closes. The window
 * behind is inert while the sheet is open.
 */
export function Sheet({
  title,
  onCancel,
  onSubmit,
  children,
}: {
  title: string;
  onCancel: () => void;
  onSubmit: () => void;
  children: ReactNode;
}) {
  const dialog = useRef<HTMLFormElement>(null);

  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    const behind = document.querySelector<HTMLElement>(".window");
    behind?.setAttribute("inert", "");
    // A sheet without fields can name its default button; a question about removing does not,
    // so Return there never removes anything.
    const first =
      dialog.current?.querySelector<HTMLElement>("[data-initial-focus]") ??
      dialog.current?.querySelector<HTMLElement>("input, textarea, button");
    first?.focus();
    return () => {
      behind?.removeAttribute("inert");
      before?.focus();
    };
  }, []);

  const onKeyDown = (event: React.KeyboardEvent) => {
    if (event.key === "Escape") {
      event.preventDefault();
      onCancel();
      return;
    }
    if (event.key !== "Tab" || !dialog.current) return;
    const focusable = Array.from(
      dialog.current.querySelectorAll<HTMLElement>(
        'input:not(:disabled), textarea:not(:disabled), button:not(:disabled), [tabindex="0"]',
      ),
    );
    if (focusable.length === 0) return;
    const first = focusable[0];
    const last = focusable[focusable.length - 1];
    if (event.shiftKey && document.activeElement === first) {
      event.preventDefault();
      last.focus();
    } else if (!event.shiftKey && document.activeElement === last) {
      event.preventDefault();
      first.focus();
    }
  };

  const submit = (event: FormEvent) => {
    event.preventDefault();
    onSubmit();
  };

  return (
    <div className="sheet-backdrop">
      <form
        ref={dialog}
        className="glass sheet"
        role="dialog"
        aria-modal="true"
        aria-labelledby="sheet-title"
        onKeyDown={onKeyDown}
        onSubmit={submit}
        noValidate
      >
        <h1 id="sheet-title" className="sheet-title">
          {title}
        </h1>
        {children}
      </form>
    </div>
  );
}

/** A grouped form section: heading, rows, and a hint or problems below. */
export function FormGroup({
  heading,
  hint,
  problems = [],
  children,
}: {
  heading?: string;
  hint?: string;
  problems?: string[];
  children: ReactNode;
}) {
  return (
    <section>
      {heading && (
        <div className="group-heading">
          <h2>{heading}</h2>
        </div>
      )}
      <ul className="group">{children}</ul>
      {problems.map((problem) => (
        <p key={problem} className="note problem" role="alert">
          {problem}
        </p>
      ))}
      {hint && problems.length === 0 && <p className="note">{hint}</p>}
    </section>
  );
}

/** A form row: label on the left, value on the right. */
export function FieldRow({
  id,
  label,
  value,
  onChange,
  invalid = false,
  inputMode,
  placeholder,
}: {
  id: string;
  label: string;
  value: string;
  onChange: (value: string) => void;
  invalid?: boolean;
  inputMode?: "numeric";
  placeholder?: string;
}) {
  return (
    <li className="row">
      <label htmlFor={id} className="row-label">
        {label}
      </label>
      <input
        id={id}
        type="text"
        className="row-input"
        value={value}
        inputMode={inputMode}
        placeholder={placeholder}
        aria-invalid={invalid || undefined}
        autoComplete="off"
        autoCorrect="off"
        autoCapitalize="off"
        spellCheck={false}
        onChange={(event) => onChange(event.target.value)}
      />
    </li>
  );
}
