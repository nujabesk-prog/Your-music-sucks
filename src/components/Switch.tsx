import { useIsRetro } from "../lib/theme";

interface SwitchProps {
  checked: boolean;
  label: string;
  onToggle: () => void;
}

/** Interrupteur des réglages. */
export function Switch({ checked, label, onToggle }: SwitchProps) {
  const retro = useIsRetro();

  if (retro) {
    return (
      <button
        type="button"
        role="switch"
        aria-checked={checked}
        aria-label={label}
        onClick={onToggle}
        className="ascii-switch"
      >
        {checked ? "ON" : "OFF"}
      </button>
    );
  }

  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      onClick={onToggle}
      className="switch"
    >
      <span aria-hidden="true" className="switch-knob" />
    </button>
  );
}
