import { useState } from "react";
import { Bookmark, Globe, Lock, Trash2 } from "./icons";
import { errorText, t } from "../lib/i18n";
import { reopenRoom } from "../lib/reopenRoom";
import { apiDeleteSavedChannel } from "../lib/tauri";
import { useRoomStore } from "../store/useRoomStore";
import type { SavedChannel } from "../types/room";
import { RoomPasswordForm } from "./RoomPasswordForm";

export function ChannelsRail() {
  const savedChannels = useRoomStore((s) => s.savedChannels);
  const setSavedChannels = useRoomStore((s) => s.setSavedChannels);
  const room = useRoomStore((s) => s.room);
  const settings = useRoomStore((s) => s.settings);
  const ticket = useRoomStore((s) => s.ticket);
  const showToast = useRoomStore((s) => s.showToast);
  const [busy, setBusy] = useState(false);
  /** Salon dont le mot de passe est en cours de saisie. */
  const [passwordFor, setPasswordFor] = useState<string | null>(null);

  if (savedChannels.length === 0) return null;

  const currentUser =
    (room && room.peers[room.local_peer_id]?.name) ||
    settings.username ||
    "nomaiden";

  const handleSwitch = async (ch: SavedChannel, password?: string) => {
    if (busy || ch.ticket === ticket) return;
    if (ch.needs_password && !password) {
      setPasswordFor((current) => (current === ch.id ? null : ch.id));
      return;
    }
    setBusy(true);
    try {
      await reopenRoom(ch, currentUser, password);
      setPasswordFor(null);
      showToast(t("Basculé vers « {room} »", { room: ch.name }), "success");
    } catch (err) {
      showToast(errorText(err), "error");
    } finally {
      setBusy(false);
    }
  };

  const handleDelete = async (e: React.MouseEvent, id: string) => {
    e.stopPropagation();
    try {
      const updated = await apiDeleteSavedChannel(id);
      setSavedChannels(updated);
    } catch (err) {
      showToast(errorText(err), "error");
    }
  };

  return (
    <aside className="hidden w-52 shrink-0 flex-col border-r border-white/[0.08] bg-sidebar xl:flex">
      <div className="flex h-11 items-center gap-2 border-b border-white/[0.08] px-3.5">
        <Bookmark className="h-3.5 w-3.5 text-zinc-400" />
        <span className="text-xs font-semibold text-zinc-100 retro:text-small retro:font-normal retro:uppercase retro:text-zinc-400">
          {t("Mes Salons")}
        </span>
      </div>

      <div className="flex-1 space-y-1 overflow-y-auto p-2">
        {savedChannels.map((ch) => {
          const isCurrent = ch.ticket === ticket;
          return (
            <div key={ch.id}>
              <div
                role="button"
                tabIndex={0}
                onClick={() => void handleSwitch(ch)}
                onKeyDown={(e) => {
                  if (e.key === "Enter" || e.key === " ") {
                    void handleSwitch(ch);
                  }
                }}
                className={`nav-item group flex cursor-pointer items-center justify-between gap-2 rounded-lg px-2.5 py-2 text-xs transition ${
                  isCurrent
                    ? "nav-item-current border border-indigo-500/30 bg-indigo-500/12 text-white"
                    : "border border-transparent text-zinc-400 hover:bg-white/[0.04] hover:text-zinc-100"
                }`}
              >
                <div className="flex min-w-0 items-center gap-2">
                  {ch.is_public ? (
                    <Globe className="h-3 w-3 shrink-0 text-zinc-500 retro:text-white" />
                  ) : (
                    <Lock className="h-3 w-3 shrink-0 text-zinc-500" />
                  )}
                  <span className="truncate">{ch.name}</span>
                </div>

                <button
                  type="button"
                  onClick={(e) => void handleDelete(e, ch.id)}
                  title={t("Supprimer du carnet")}
                  className="cursor-pointer opacity-0 transition hover:text-rose-300 group-hover:opacity-100"
                >
                  <Trash2 className="h-3 w-3" />
                </button>
              </div>
              {ch.needs_password && passwordFor === ch.id && (
                <RoomPasswordForm
                  channel={ch}
                  disabled={busy}
                  onSubmit={(password) => void handleSwitch(ch, password)}
                />
              )}
            </div>
          );
        })}
      </div>
    </aside>
  );
}
