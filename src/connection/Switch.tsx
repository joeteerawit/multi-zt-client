/** A switch: 36x16 in lists, 54x24 in the menu bar popover. */
export function Switch({
  checked,
  label,
  onChange,
  size = "list",
  disabled = false,
}: {
  checked: boolean;
  label: string;
  onChange: (checked: boolean) => void;
  size?: "list" | "menu";
  disabled?: boolean;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      disabled={disabled}
      className={`switch switch-${size}`}
      onClick={() => onChange(!checked)}
    >
      <span className={checked ? "track track-on" : "track"}>
        <span className="knob" />
      </span>
    </button>
  );
}
