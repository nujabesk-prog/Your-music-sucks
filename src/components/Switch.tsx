interface SwitchProps {
  checked: boolean;
  label: string;
  tone?: "indigo" | "emerald";
  onToggle: () => void;
}

/** Interrupteur des réglages. */
export function Switch({
  checked,
  label,
  tone = "indigo",
  onToggle,
}: SwitchProps) {
  const onClass = tone === "emerald" ? "bg-emerald-500" : "bg-indigo-500";
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      onClick={onToggle}
      className={`relative mt-0.5 h-5 w-9 shrink-0 cursor-pointer rounded-full transition ${
        checked ? onClass : "bg-zinc-700"
      }`}
    >
      <span
        className={`block h-3.5 w-3.5 rounded-full bg-white transition-transform ${
          checked ? "translate-x-4.5" : "translate-x-1"
        }`}
      />
    </button>
  );
}
