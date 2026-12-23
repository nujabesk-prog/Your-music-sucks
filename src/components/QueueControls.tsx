import { errorText, t } from "../lib/i18n";
import { apiEditQueue, apiSetQueueMode } from "../lib/tauri";
import { useRoomStore } from "../store/useRoomStore";
import type { QueueMode, RoomState, Track } from "../types/room";
import { ArrowDown, ArrowUp, X } from "./icons";

const MODES = [
  {
    id: "take_turns",
    label: "Chacun son tour",
    hint: "Un morceau par personne, dans l'ordre d'arrivée dans le salon.",
  },
  {
    id: "free",
    label: "Libre",
    hint: "Les morceaux passent dans l'ordre d'ajout. L'hôte peut tous les déplacer.",
  },
] as const satisfies { id: QueueMode; label: string; hint: string }[];

async function run(action: Promise<void>) {
  try {
    await action;
  } catch (err) {
    useRoomStore.getState().showToast(errorText(err), "error");
  }
}

/** Ordre de passage du salon : l'hôte le choisit, les autres le voient. */
export function QueueModePicker() {
  const mode = useRoomStore((s) => s.room?.queue_mode);
  const isHost = useRoomStore((s) => s.room?.is_host ?? false);
  const current = MODES.find((m) => m.id === mode);
  if (!current) return null;

  return (
    <div className="shrink-0 border-b border-white/[0.06] px-3.5 py-2 text-[11px]">
      {isHost ? (
        <div
          role="group"
          aria-label={t("Ordre de passage")}
          className="flex gap-1.5"
        >
          {MODES.map(({ id, label }) => (
            <button
              key={id}
              type="button"
              aria-pressed={id === mode}
              onClick={() => id !== mode && void run(apiSetQueueMode(id))}
              className={`flex-1 cursor-pointer rounded-md py-1 font-mono transition ${
                id === mode
                  ? "bg-white/[0.1] text-white"
                  : "text-zinc-500 hover:text-zinc-300"
              }`}
            >
              {t(label)}
            </button>
          ))}
        </div>
      ) : (
        <p className="text-zinc-200">
          {t("Mode choisi par l'hôte : {mode}", { mode: t(current.label) })}
        </p>
      )}
      <p className="mt-1 text-zinc-400">{t(current.hint)}</p>
    </div>
  );
}

/** Droits de l'utilisateur sur un morceau, tels que l'hôte les vérifie (`edit_queue`). */
function queueRights(room: RoomState, track: Track, index: number) {
  const isMine = (other: Track) => other.added_by === room.local_peer_id;
  const movesAll = room.is_host && room.queue_mode === "free";
  const canSwap = (other: Track) => movesAll || isMine(other);
  return {
    canRemove: room.is_host || isMine(track),
    canMove: canSwap(track),
    canMoveUp: room.queue.slice(0, index).some(canSwap),
    canMoveDown: room.queue.slice(index + 1).some(canSwap),
  };
}

const BUTTON_CLASS =
  "cursor-pointer rounded-md px-1.5 py-0.5 text-zinc-500 transition hover:bg-white/[0.06] hover:text-zinc-200 disabled:pointer-events-none disabled:opacity-30";

/** Boutons d'un morceau en file : le déplacer et le retirer, selon ses droits. */
export function QueueTrackActions({
  track,
  index,
}: {
  track: Track;
  index: number;
}) {
  const room = useRoomStore((s) => s.room);
  if (!room) return null;
  const { canRemove, canMove, canMoveUp, canMoveDown } = queueRights(
    room,
    track,
    index,
  );
  if (!canRemove) return null;

  const move = (earlier: boolean) =>
    void run(apiEditQueue({ kind: "move", track_id: track.id, earlier }));

  return (
    <div className="-mr-1.5 flex shrink-0 items-center">
      {canMove && (canMoveUp || canMoveDown) && (
        <div className="flex flex-col">
          <button
            type="button"
            disabled={!canMoveUp}
            onClick={() => move(true)}
            title={t("Faire passer plus tôt")}
            aria-label={t("Faire passer {title} plus tôt", {
              title: track.title,
            })}
            className={BUTTON_CLASS}
          >
            <ArrowUp className="h-3.5 w-3.5" />
          </button>
          <button
            type="button"
            disabled={!canMoveDown}
            onClick={() => move(false)}
            title={t("Faire passer plus tard")}
            aria-label={t("Faire passer {title} plus tard", {
              title: track.title,
            })}
            className={BUTTON_CLASS}
          >
            <ArrowDown className="h-3.5 w-3.5" />
          </button>
        </div>
      )}
      <button
        type="button"
        onClick={() =>
          void run(apiEditQueue({ kind: "remove", track_id: track.id }))
        }
        title={t("Retirer de la queue")}
        aria-label={t("Retirer {title} de la queue", { title: track.title })}
        className={BUTTON_CLASS}
      >
        <X className="h-3.5 w-3.5" />
      </button>
    </div>
  );
}
