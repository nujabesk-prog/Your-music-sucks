import { useState, type FormEvent } from "react";
import { t } from "../lib/i18n";
import type { SavedChannel } from "../types/room";

/** Mot de passe demandé sous un salon du carnet avant de le rouvrir. */
export function RoomPasswordForm({
  channel,
  disabled = false,
  onSubmit,
}: {
  channel: SavedChannel;
  disabled?: boolean;
  onSubmit: (password: string) => void;
}) {
  const [password, setPassword] = useState("");

  const handleSubmit = (e: FormEvent) => {
    e.preventDefault();
    if (password.trim()) onSubmit(password);
  };

  return (
    <form onSubmit={handleSubmit} className="mt-2 flex gap-1.5">
      <input
        type="password"
        autoFocus
        value={password}
        onChange={(e) => setPassword(e.target.value)}
        placeholder={t("Mot de passe du salon")}
        aria-label={t("Mot de passe du salon")}
        className="min-w-0 flex-1 rounded-md border border-white/[0.08] bg-ground px-2.5 py-1 font-mono text-xs text-white placeholder-zinc-600 outline-none transition focus:border-indigo-500/60"
      />
      <button
        type="submit"
        disabled={disabled || !password.trim()}
        className="shrink-0 cursor-pointer rounded-md bg-white/[0.07] px-2.5 py-1 text-xs text-zinc-200 transition hover:bg-white/[0.14] disabled:cursor-not-allowed disabled:opacity-50"
      >
        {channel.is_host ? t("Relancer") : t("Rejoindre")}
      </button>
    </form>
  );
}
