import {
  Check,
  Copy,
  Disc3,
  Globe,
  Lock,
  LogOut,
  Radio,
  ShieldCheck,
  Sliders,
  Speaker,
  Users,
} from "lucide-react";
import { useState } from "react";
import { apiLeaveRoom, apiSelectAudioDevice } from "../lib/tauri";
import { useRoomStore } from "../store/useRoomStore";

export function TopBar() {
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

  const peers = Object.values(room.peers);

  const privacyBadge = settings.privacy_relay_only
    ? {
        label: "IP Masquée (Relais)",
        dotClass: "bg-emerald-400 shadow-[0_0_8px_rgba(52,211,153,0.7)]",
        isProtected: true,
      }
    : p2pStatus === "connected_direct"
      ? {
          label: "P2P Direct",
          dotClass: "bg-sky-400 shadow-[0_0_8px_rgba(56,189,248,0.6)]",
          isProtected: false,
        }
      : p2pStatus === "connecting"
        ? {
            label: "Connexion…",
            dotClass: "bg-amber-400 animate-pulse",
            isProtected: false,
          }
        : {
            label: "Relais Iroh",
            dotClass: "bg-sky-400",
            isProtected: false,
          };

  const handleCopyTicket = async () => {
    if (!ticket) {
      showToast("Aucun ticket disponible pour ce salon", "info");
      return;
    }
    try {
      await navigator.clipboard.writeText(ticket);
      setCopied(true);
      showToast("Ticket de salon copié dans le presse-papiers", "success");
      window.setTimeout(() => setCopied(false), 1800);
    } catch {
      showToast("Impossible d'accéder au presse-papiers", "error");
    }
  };

  const handleDeviceChange = async (deviceId: string) => {
    setSelectedDeviceId(deviceId);
    try {
      await apiSelectAudioDevice(deviceId);
      const chosen = devices.find((d) => d.id === deviceId);
      if (chosen) {
        showToast(`Sortie audio : ${chosen.name}`, "info");
      }
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      showToast(msg, "error");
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
      className="flex h-12 shrink-0 items-center justify-between border-b border-white/[0.08] bg-[#12141A]/90 px-4 backdrop-blur-md"
    >
      {/* Gauche : identité du salon + visibilité + bouton ticket */}
      <div className="flex min-w-0 items-center gap-2.5">
        <div className="flex items-center gap-2">
          <Disc3 className="h-4 w-4 shrink-0 text-indigo-400" />
          <span className="truncate text-sm font-medium text-white">
            {room.room_name}
          </span>
          <span
            className="hidden items-center gap-1 rounded border border-white/[0.08] bg-[#0B0C10] px-1.5 py-0.5 font-mono text-[10px] text-zinc-400 sm:inline-flex"
            title={room.is_public ? "Salon public" : "Salon privé"}
          >
            {room.is_public ? (
              <Globe className="h-2.5 w-2.5 text-indigo-400" />
            ) : (
              <Lock className="h-2.5 w-2.5 text-zinc-500" />
            )}
            {room.is_public ? "PUBLIC" : "PRIVÉ"}
          </span>
        </div>

        <button
          type="button"
          onClick={handleCopyTicket}
          className="flex cursor-pointer items-center gap-1.5 rounded-md border border-white/[0.08] bg-white/[0.03] px-2.5 py-1 font-mono text-[11px] text-zinc-300 transition hover:border-white/[0.16] hover:bg-white/[0.07] hover:text-white"
        >
          {copied ? (
            <Check className="h-3.5 w-3.5 text-emerald-400" />
          ) : (
            <Copy className="h-3.5 w-3.5 text-zinc-400" />
          )}
          <span>{copied ? "Copié" : "Copier le ticket"}</span>
        </button>
      </div>

      {/* Centre : pastilles des pairs connectés */}
      <div className="hidden items-center gap-1.5 lg:flex">
        <Users className="mr-1 h-3.5 w-3.5 text-zinc-500" />
        {peers.slice(0, 5).map((peer) => (
          <span
            key={peer.id}
            className="flex items-center gap-1.5 rounded-full border border-white/[0.08] bg-[#0B0C10] px-2.5 py-0.5 text-[11px] text-zinc-300"
          >
            <span
              className={`h-1.5 w-1.5 rounded-full ${
                peer.is_host ? "bg-indigo-400" : "bg-emerald-400"
              }`}
            />
            <span className="max-w-24 truncate">{peer.name}</span>
          </span>
        ))}
        {peers.length > 5 && (
          <span className="font-mono text-[11px] text-zinc-400">
            +{peers.length - 5}
          </span>
        )}
      </div>

      {/* Droite : sélecteur cpal + badge IP Masquée / P2P + réglages + quitter */}
      <div className="flex items-center gap-2">
        <div className="flex items-center gap-1.5 rounded-md border border-white/[0.08] bg-[#0B0C10] px-2 py-1">
          <Speaker className="h-3.5 w-3.5 shrink-0 text-zinc-400" />
          <select
            aria-label="Périphérique de sortie audio"
            value={selectedDeviceId}
            onChange={(e) => void handleDeviceChange(e.target.value)}
            className="max-w-40 cursor-pointer bg-transparent font-mono text-[11px] text-zinc-200 outline-none"
          >
            {devices.length === 0 ? (
              <option value="default" className="bg-[#12141A]">
                Sortie par défaut
              </option>
            ) : (
              devices.map((dev) => (
                <option key={dev.id} value={dev.id} className="bg-[#12141A]">
                  {dev.name}
                </option>
              ))
            )}
          </select>
        </div>

        <button
          type="button"
          onClick={() => setSettingsOpen(true)}
          title="Réglages confidentialité IP & audio"
          className="flex cursor-pointer items-center gap-1.5 rounded-md border border-white/[0.08] bg-[#0B0C10] px-2.5 py-1 transition hover:border-white/[0.16]"
        >
          {privacyBadge.isProtected ? (
            <ShieldCheck className="h-3.5 w-3.5 text-emerald-400" />
          ) : (
            <Radio className="h-3 w-3 text-sky-400" />
          )}
          <span
            className={`h-1.5 w-1.5 rounded-full ${privacyBadge.dotClass}`}
          />
          <span className="font-mono text-[11px] text-zinc-200">
            {privacyBadge.label}
          </span>
        </button>

        <button
          type="button"
          onClick={() => setSettingsOpen(true)}
          title="Réglages"
          className="flex h-7 w-7 cursor-pointer items-center justify-center rounded-md border border-white/[0.08] text-zinc-400 transition hover:border-white/[0.16] hover:text-white"
        >
          <Sliders className="h-3.5 w-3.5" />
        </button>

        <button
          type="button"
          onClick={() => void handleLeave()}
          title="Quitter le salon"
          className="flex h-7 w-7 cursor-pointer items-center justify-center rounded-md border border-white/[0.08] text-zinc-400 transition hover:border-rose-500/40 hover:bg-rose-500/10 hover:text-rose-300"
        >
          <LogOut className="h-3.5 w-3.5" />
        </button>
      </div>
    </header>
  );
}
