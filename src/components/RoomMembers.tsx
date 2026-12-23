import { useState } from "react";
import { t } from "../lib/i18n";
import { useIsRetro } from "../lib/theme";
import { useRoomStore } from "../store/useRoomStore";
import type { PeerInfo } from "../types/room";
import { Users } from "./icons";

/** L'hôte d'abord, puis l'utilisateur local, puis les autres par ordre alphabétique. */
function sortMembers(peers: PeerInfo[], localId: string): PeerInfo[] {
  const rank = (peer: PeerInfo) =>
    peer.is_host ? 0 : peer.id === localId ? 1 : 2;
  return [...peers].sort(
    (a, b) => rank(a) - rank(b) || a.name.localeCompare(b.name),
  );
}

/** Barre du chat : le nombre de membres, et leur liste quand on clique dessus. */
export function RoomMembers() {
  const retro = useIsRetro();
  const peers = useRoomStore((s) => s.room?.peers);
  const localId = useRoomStore((s) => s.room?.local_peer_id ?? "");
  const [open, setOpen] = useState(false);

  if (!peers) return null;
  const members = Object.values(peers);

  return (
    <div className="shrink-0 border-b border-white/[0.06]">
      <div className="flex h-9 items-center justify-between pl-3.5 pr-2">
        <span className="text-[11px] text-zinc-400">
          {open && t("Membres du salon")}
        </span>
        <button
          type="button"
          onClick={() => setOpen(!open)}
          aria-expanded={open}
          aria-label={t("Membres du salon ({count})", { count: members.length })}
          title={open ? t("Masquer les membres") : t("Afficher les membres")}
          className={`flex cursor-pointer items-center gap-1.5 rounded-md px-2 py-1 transition ${
            open
              ? "bg-white/[0.1] text-white"
              : "text-zinc-400 hover:bg-white/[0.06] hover:text-zinc-200"
          }`}
        >
          <Users className="h-4 w-4" />
          <span className="font-mono text-[11px]">{members.length}</span>
        </button>
      </div>

      {open && (
        <ul className="max-h-48 space-y-1.5 overflow-y-auto px-3.5 pb-3 text-xs">
          {sortMembers(members, localId).map((peer) => (
            <li key={peer.id} className="flex items-center gap-2">
              {retro ? (
                // Comme sur IRC, « @ » désigne la personne qui tient le salon.
                <span aria-hidden="true" className="w-[1ch] text-zinc-400">
                  {peer.is_host && "@"}
                </span>
              ) : (
                <span
                  aria-hidden="true"
                  className={`h-1.5 w-1.5 shrink-0 rounded-full ${
                    peer.is_host ? "bg-indigo-400" : "bg-emerald-400"
                  }`}
                />
              )}
              <span className="truncate text-zinc-100" title={peer.name}>
                {peer.name}
              </span>
              {peer.id === localId && (
                <span className="shrink-0 text-zinc-500">{t("(vous)")}</span>
              )}
              {peer.is_host && (
                <span className="ml-auto shrink-0 text-[11px] text-zinc-400">
                  {t("hôte")}
                </span>
              )}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
