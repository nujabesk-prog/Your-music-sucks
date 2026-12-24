import {
  Check,
  ChevronDown,
  Copy,
  Disc3,
  Globe,
  Lock,
  LogOut,
  Shield,
  Sliders,
  Speaker,
} from "./icons";
import { useState } from "react";
import { errorText, t, tBackend } from "../lib/i18n";
import { apiLeaveRoom, apiSelectAudioDevice } from "../lib/tauri";
import { useIsRetro } from "../lib/theme";
import { useRoomStore } from "../store/useRoomStore";

export function TopBar() {
  const retro = useIsRetro();
  const room = useRoomStore((s) => s.room);
  const ticket = useRoomStore((s) => s.ticket);
  const p2pStatus = useRoomStore((s) => s.p2pStatus);
  const settings = useRoomStore((s) => s.settings);
  const devices = useRoomStore((s) => s.devices);
  const selectedDeviceId = useRoomStore((s) => s.selectedDeviceId);
  const setSelectedDeviceId = useRoomStore((s) => s.setSelectedDeviceId);
  const setSettingsOpen = useRoomStore((s) => s.setSettingsOpen);
  const showToast = useRoomStore((s) => s.showToast);
  const resetSession = useRoomStore((s) => s.resetSession);

  const [copied, setCopied] = useState(false);

  if (!room) return null;

  const isConnected =
    p2pStatus === "connected_direct" || p2pStatus === "connected_relay";
  const statusLabel = isConnected ? t("Connecté") : t("En attente");
  const statusDotClass = isConnected
    ? "bg-emerald-400"
    : p2pStatus === "connecting"
      ? "bg-amber-400 animate-pulse"
      : "bg-zinc-500";

  const handleCopyTicket = async () => {
    if (!ticket) {
      showToast(t("Aucun ticket disponible pour ce salon"), "info");
      return;
    }
    try {
      await navigator.clipboard.writeText(ticket);
      setCopied(true);
      showToast(t("Ticket de salon copié dans le presse-papiers"), "success");
      window.setTimeout(() => setCopied(false), 1800);
    } catch {
      showToast(t("Impossible d'accéder au presse-papiers"), "error");
    }
  };

  const handleDeviceChange = async (deviceId: string) => {
    setSelectedDeviceId(deviceId);
    try {
      await apiSelectAudioDevice(deviceId);
      const chosen = devices.find((d) => d.id === deviceId);
      if (chosen) {
        showToast(
          t("Sortie audio : {device}", { device: tBackend(chosen.name) }),
          "info",
        );
      }
    } catch (err) {
      showToast(errorText(err), "error");
    }
  };

  const handleLeave = async () => {
    try {
      await apiLeaveRoom();
    } finally {
      resetSession();
    }
  };

  return (
    <header
      data-tauri-drag-region
      className="app-header flex h-12 shrink-0 items-center justify-between gap-2 border-b border-white/[0.08] bg-panel/90 px-4 max-[800px]:h-10 max-[800px]:px-2.5 [@media(height<240px)]:hidden"
    >
      {/* Gauche : identité du salon + visibilité + bouton ticket */}
      <div className="flex min-w-0 items-center gap-2.5">
        <div className="flex min-w-0 items-center gap-2">
          <Disc3 className="h-4 w-4 shrink-0 text-zinc-400 retro:text-white" />
          <span className="truncate text-sm font-medium text-white">
            {room.room_name}
          </span>
          <span
            className="label hidden items-center gap-1 rounded border border-white/[0.08] bg-ground px-1.5 py-0.5 text-tiny text-zinc-400 min-[800px]:inline-flex"
            title={room.is_public ? t("Salon public") : t("Salon privé")}
          >
            {room.is_public ? (
              <Globe className="h-3 w-3 text-zinc-400 retro:h-2.5 retro:w-2.5 retro:text-white" />
            ) : (
              <Lock className="h-3 w-3 text-zinc-500 retro:h-2.5 retro:w-2.5" />
            )}
            {retro
              ? room.is_public
                ? t("PUBLIC")
                : t("PRIVÉ")
              : room.is_public
                ? t("Public")
                : t("Privé")}
          </span>
        </div>

        <button
          type="button"
          onClick={handleCopyTicket}
          title={t("Copier le ticket")}
          aria-label={t("Copier le ticket")}
          className="btn flex shrink-0 cursor-pointer items-center gap-1.5 rounded-md border border-white/[0.08] bg-white/[0.03] px-2.5 py-1 text-small text-zinc-300 transition hover:border-white/[0.16] hover:bg-white/[0.07] hover:text-white"
        >
          {copied ? (
            <Check decor className="h-3.5 w-3.5 text-emerald-400" />
          ) : (
            <Copy decor className="h-3.5 w-3.5 text-zinc-400" />
          )}
          {/* Le thème rétro n'a pas d'icône ici : une abréviation remplace le libellé. */}
          {retro && <span className="min-[800px]:hidden">{copied ? "ok" : "cp"}</span>}
          <span className="max-[800px]:hidden">
            {copied ? t("Copié") : t("Copier le ticket")}
          </span>
        </button>
      </div>

      {/* Droite : sélecteur audio + statut + icône confidentialité + réglages + quitter */}
      <div className="flex shrink-0 items-center gap-2 max-[800px]:gap-1.5">
        {/* Étroit : il ne reste que l'icône, et la liste, invisible, la recouvre. */}
        <div className="btn relative flex items-center gap-1.5 rounded-md border border-white/[0.08] bg-ground px-2 py-1 focus-within:border-white/[0.3] max-[800px]:h-7">
          <Speaker className="h-3.5 w-3.5 shrink-0 text-zinc-400" />
          <div className="relative flex items-center max-[800px]:absolute max-[800px]:inset-0 max-[800px]:opacity-0">
            <select
              aria-label={t("Périphérique de sortie audio")}
              value={selectedDeviceId}
              onChange={(e) => void handleDeviceChange(e.target.value)}
              className="max-w-40 max-[800px]:h-full max-[800px]:w-full cursor-pointer appearance-none truncate bg-transparent pr-5 text-small text-zinc-200 outline-none"
            >
              {devices.length === 0 ? (
                <option value="default" className="bg-panel">
                  {t("Sortie par défaut")}
                </option>
              ) : (
                devices.map((dev) => (
                  <option key={dev.id} value={dev.id} className="bg-panel">
                    {tBackend(dev.name)}
                  </option>
                ))
              )}
            </select>
            <ChevronDown className="pointer-events-none absolute right-0 h-3.5 w-3.5 text-zinc-400" />
          </div>
        </div>

        <div
          className="status flex items-center gap-1.5 rounded-md border border-white/[0.08] bg-ground px-2.5 py-1 max-[800px]:h-7"
          title={statusLabel}
        >
          <span className={`h-1.5 w-1.5 rounded-full ${statusDotClass}`} />
          <span className="text-small text-zinc-200 max-[800px]:sr-only">
            {statusLabel}
          </span>
        </div>

        {settings.privacy_relay_only && (
          <button
            type="button"
            onClick={() => setSettingsOpen(true)}
            title={t("Connexion protégée")}
            aria-label={t("Connexion protégée")}
            className="btn flex h-7 w-7 cursor-pointer items-center justify-center rounded-md border border-white/[0.08] text-emerald-400 max-[440px]:hidden transition hover:border-white/[0.16] hover:text-emerald-300"
          >
            <Shield className="h-3.5 w-3.5" />
          </button>
        )}

        <button
          type="button"
          onClick={() => setSettingsOpen(true)}
          title={t("Réglages")}
          className="btn flex h-7 w-7 cursor-pointer items-center justify-center rounded-md border border-white/[0.08] text-zinc-400 transition hover:border-white/[0.16] hover:text-white"
        >
          <Sliders className="h-3.5 w-3.5" />
        </button>

        <button
          type="button"
          onClick={() => void handleLeave()}
          title={t("Quitter le salon")}
          className="btn flex h-7 w-7 cursor-pointer items-center justify-center rounded-md border border-white/[0.08] text-zinc-400 transition hover:border-rose-500/40 hover:bg-rose-500/10 hover:text-rose-300"
        >
          <LogOut className="h-3.5 w-3.5" />
        </button>
      </div>
    </header>
  );
}
