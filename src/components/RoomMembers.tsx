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

interface MembersButtonProps {
  open: boolean;
  onToggle: () => void;
}

/** Nombre de membres du salon ; un clic déplie ou replie leur liste. */
export function MembersButton({ open, onToggle }: MembersButtonProps) {
  const count = useRoomStore((s) => Object.keys(s.room?.peers ?? {}).length);

  return (
    <button
      type="button"
      onClick={onToggle}
      aria-expanded={open}
      aria-label={t("Membres du salon ({count})", { count })}
      title={open ? t("Masquer les membres") : t("Afficher les membres")}
      className={`my-auto ml-1 flex shrink-0 cursor-pointer items-center gap-1.5 rounded-md px-2 py-1.5 transition ${
        open
          ? "bg-white/[0.1] text-white"
          : "text-zinc-400 hover:bg-white/[0.06] hover:text-zinc-200"
      }`}
    >
      <Users className="h-4 w-4" />
      <span className="font-mono text-[11px]">{count}</span>
    </button>
  );
}

/** Liste des membres du salon, au-dessus des messages. */
export function MembersList() {
  const retro = useIsRetro();
  const peers = useRoomStore((s) => s.room?.peers);
  const localId = useRoomStore((s) => s.room?.local_peer_id ?? "");

  if (!peers) return null;

  return (
    <ul
      aria-label={t("Membres du salon")}
      className="max-h-48 shrink-0 space-y-1.5 overflow-y-auto border-b border-white/[0.06] px-3.5 py-3 text-xs"
    >
      {sortMembers(Object.values(peers), localId).map((peer) => (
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
  );
}
