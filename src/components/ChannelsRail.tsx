import { Bookmark, Globe, Lock, Trash2 } from "lucide-react";
import { errorText, t } from "../lib/i18n";
import {
  apiCreateRoom,
  apiDeleteSavedChannel,
  apiGetSavedChannels,
  apiJoinRoom,
} from "../lib/tauri";
import { useRoomStore } from "../store/useRoomStore";
import type { SavedChannel } from "../types/room";

export function ChannelsRail() {
  const savedChannels = useRoomStore((s) => s.savedChannels);
  const setSavedChannels = useRoomStore((s) => s.setSavedChannels);
  const room = useRoomStore((s) => s.room);
  const settings = useRoomStore((s) => s.settings);
  const applyRoomState = useRoomStore((s) => s.applyRoomState);
  const setTicket = useRoomStore((s) => s.setTicket);
  const setP2pStatus = useRoomStore((s) => s.setP2pStatus);
  const showToast = useRoomStore((s) => s.showToast);

  if (savedChannels.length === 0) return null;

  const currentUser =
    (room && room.peers[room.local_peer_id]?.name) ||
    settings.username ||
    "nomaiden";

  const handleSwitch = async (ch: SavedChannel) => {
    if (room && ch.name === room.room_name) return;
    try {
      const snapshot = ch.is_host
        ? await apiCreateRoom(ch.name, currentUser, ch.is_public)
        : await apiJoinRoom(ch.ticket, currentUser);
      applyRoomState(snapshot.state);
      setTicket(snapshot.ticket);
      setP2pStatus(snapshot.p2p_status);
      const updated = await apiGetSavedChannels();
      setSavedChannels(updated);
      showToast(t("Basculé vers « {room} »", { room: ch.name }), "success");
    } catch (err) {
      showToast(errorText(err), "error");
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
    <aside className="hidden w-52 shrink-0 flex-col border-r border-white/[0.08] bg-[#101218] xl:flex">
      <div className="flex h-11 items-center gap-2 border-b border-white/[0.08] px-3.5">
        <Bookmark className="h-3.5 w-3.5 text-indigo-400" />
        <span className="font-mono text-[11px] uppercase tracking-wider text-zinc-400">
          {t("Mes Salons")}
        </span>
      </div>

      <div className="flex-1 space-y-1 overflow-y-auto p-2">
        {savedChannels.map((ch) => {
          const isCurrent = room?.room_name === ch.name;
          return (
            <div
              key={ch.id}
              role="button"
              tabIndex={0}
              onClick={() => void handleSwitch(ch)}
              onKeyDown={(e) => {
                if (e.key === "Enter" || e.key === " ") {
                  void handleSwitch(ch);
                }
              }}
              className={`group flex cursor-pointer items-center justify-between gap-2 rounded-lg px-2.5 py-2 text-xs transition ${
                isCurrent
                  ? "border border-indigo-500/30 bg-indigo-500/12 text-white"
                  : "border border-transparent text-zinc-400 hover:bg-white/[0.04] hover:text-zinc-100"
              }`}
            >
              <div className="flex min-w-0 items-center gap-2">
                {ch.is_public ? (
                  <Globe className="h-3 w-3 shrink-0 text-indigo-400" />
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
          );
        })}
      </div>
    </aside>
  );
}
