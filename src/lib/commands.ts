import { t, tExact } from "./i18n";
import { useRoomStore } from "../store/useRoomStore";
import {
  formatBadge,
  formatLength,
  formatSourceLabel,
  type ChatEntry,
} from "../types/room";
import {
  apiEndLive,
  apiPausePlayback,
  apiRequestLive,
  apiRequestPlay,
  apiRequestSkip,
  apiResumePlayback,
  apiSendChatMessage,
} from "./tauri";

export interface ParsedCommand {
  name: string;
  args: string;
}

/**
 * Parse une commande de chat acceptant les préfixes `!` et `m!`.
 */
export function parseChatCommand(raw: string): ParsedCommand | null {
  const trimmed = raw.trim();
  let body: string | null = null;
  if (trimmed.startsWith("m!")) {
    body = trimmed.slice(2);
  } else if (trimmed.startsWith("!")) {
    body = trimmed.slice(1);
  }
  if (!body) return null;

  const spaceIdx = body.search(/\s/);
  if (spaceIdx === -1) {
    return { name: body.toLowerCase(), args: "" };
  }
  return {
    name: body.slice(0, spaceIdx).toLowerCase(),
    args: body.slice(spaceIdx + 1).trim(),
  };
}

/** Attente maximale entre le tour d'une personne et son live (`MAX_LIVE_DELAY_SECS`). */
const MAX_LIVE_DELAY_SECS = 60;

/**
 * Délai de `!live --20`, en secondes ; `null` si ce n'est pas un délai valable.
 * Certains systèmes remplacent « -- » par un tiret long pendant la saisie.
 */
export function parseLiveDelay(args: string): number | null {
  if (!args) return 0;
  const digits = /^(?:--|[—–-])?\s*(\d+)\s*s?$/i.exec(args)?.[1];
  const delay = Number(digits ?? NaN);
  return delay <= MAX_LIVE_DELAY_SECS ? delay : null;
}

/** Aide des commandes, « commande — effet » : pour `!help` et la fenêtre d'aide. */
export function commandHelp(): string[] {
  return [
    t(
      "!play <URL ou recherche> — Ajoute YouTube, SoundCloud ou lien Spotify",
    ),
    t(
      "!live — Votre tour venu, tout le monde entend votre entrée son (instrument, Ableton...)",
    ),
    t(
      "!live --20 — Pareil, avec 20 secondes pour vous préparer (60 au maximum)",
    ),
    t(
      "!endlive — Termine le live (hôte et personne en live), sinon il s'arrête après 60 secondes sans son",
    ),
    t("!skip — Passe votre morceau ou lance un vote de majorité stricte"),
    t("!pause / !resume — Met en pause ou reprend pour tout le salon"),
    t("!queue — Affiche la queue (local)"),
    t("!np — Affiche le morceau en cours et son format réel (local)"),
    t("!help — Affiche cette aide (local uniquement)"),
    t("Glisser-déposer — Partage un fichier audio dans le salon"),
  ];
}

function pushLocalCard(
  kind: ChatEntry["kind"],
  content: string,
  meta: string | null = null,
) {
  useRoomStore.getState().appendMessage({
    id: crypto.randomUUID(),
    kind,
    sender_name: "Local",
    content,
    meta,
  });
}

/**
 * Exécute une saisie de chat :
 * - `!help`, `!queue`, `!np` : traités localement (non diffusés sur le réseau)
 * - `!play`, `!live`, `!endlive`, `!skip`, `!pause`, `!resume` : envoyés au backend Rust autoritaire
 * - Texte normal : diffusé dans le chat du salon
 */
export async function executeChatInput(rawInput: string): Promise<void> {
  const trimmed = rawInput.trim();
  if (!trimmed) return;

  const cmd = parseChatCommand(trimmed);
  if (!cmd) {
    await apiSendChatMessage(trimmed);
    return;
  }

  const store = useRoomStore.getState();

  switch (cmd.name) {
    case "help": {
      pushLocalCard(
        "help_local",
        t("Commandes disponibles (préfixes ! ou m!)"),
        commandHelp().join("\n"),
      );
      return;
    }

    case "queue": {
      const room = store.room;
      if (!room) return;
      const lines: string[] = [];
      if (room.playback.current_track) {
        const cur = room.playback.current_track;
        lines.push(
          t("▶ En cours : {track}", {
            track: `${cur.title} — ${tExact(cur.artist)} [${formatBadge(cur)}]`,
          }),
        );
      }
      if (room.queue.length === 0) {
        lines.push(t("Aucun morceau en attente dans la queue."));
      } else {
        room.queue.forEach((track, idx) => {
          lines.push(
            `${idx + 1}. ${track.title} — ${tExact(track.artist)} (${formatLength(track)}) · ${track.added_by_name}`,
          );
        });
      }
      pushLocalCard(
        "queue_local",
        t("Queue ({count} à venir)", { count: room.queue.length }),
        lines.join("\n"),
      );
      return;
    }

    case "np": {
      const current = store.room?.playback.current_track;
      if (!current) {
        pushLocalCard("np_local", t("Aucun morceau en cours de lecture."));
        return;
      }
      const badge = formatBadge(current);
      const src = tExact(formatSourceLabel(current));
      pushLocalCard(
        "np_local",
        `${current.title} — ${tExact(current.artist)}`,
        t("Format : {format} · Source : {source} · Ajouté par {name}", {
          format: badge,
          source: src,
          name: current.added_by_name,
        }),
      );
      return;
    }

    case "play": {
      if (!cmd.args) {
        store.showToast(t("Usage : !play <URL ou recherche>"), "error");
        return;
      }
      await apiSendChatMessage(trimmed);
      await apiRequestPlay(cmd.args);
      return;
    }

    case "live": {
      const delay = parseLiveDelay(cmd.args);
      if (delay === null) {
        store.showToast(
          t("Usage : !live, ou !live --20 (60 secondes au maximum)"),
          "error",
        );
        return;
      }
      await apiSendChatMessage(trimmed);
      await apiRequestLive(delay);
      return;
    }

    case "endlive": {
      await apiSendChatMessage(trimmed);
      await apiEndLive();
      return;
    }

    case "skip": {
      await apiSendChatMessage(trimmed);
      await apiRequestSkip();
      return;
    }

    case "pause": {
      await apiSendChatMessage(trimmed);
      await apiPausePlayback();
      return;
    }

    case "resume": {
      await apiSendChatMessage(trimmed);
      await apiResumePlayback();
      return;
    }

    default: {
      pushLocalCard(
        "system",
        t("Commande inconnue : !{name}", { name: cmd.name }),
        t("Tapez !help pour voir la liste des commandes."),
      );
    }
  }
}
