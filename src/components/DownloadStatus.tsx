import { t } from "../lib/i18n";
import { apiTogglePlayPause } from "../lib/tauri";
import type { RoomState } from "../types/room";

/** Qui reçoit encore le morceau actif, et où il en est : « Léo 45 % ». */
export function DownloadStatus({ room }: { room: RoomState }) {
  const receiving = Object.entries(room.playback.downloads)
    .filter(([id]) => room.peers[id])
    .map(([id, { received_bytes, total_bytes }]) => {
      const name = id === room.local_peer_id ? t("Vous") : room.peers[id].name;
      if (total_bytes <= 0) return name;
      const percent = Math.floor((received_bytes / total_bytes) * 100);
      return `${name} ${Math.min(percent, 100)} %`;
    });
  if (receiving.length === 0) return null;
  return (
    <span className="download-status block normal-case tracking-normal">
      <span>
        {t("Réception du morceau : {members}", {
          members: receiving.join(", "),
        })}
      </span>
      {room.is_host && room.playback.status === "buffering" && (
        <button
          type="button"
          onClick={() => void apiTogglePlayPause()}
          className="ml-2 cursor-pointer text-zinc-300 underline underline-offset-2 transition hover:text-white"
        >
          {t("Lancer sans attendre")}
        </button>
      )}
    </span>
  );
}
