import { useRoomStore } from "../store/useRoomStore";
import {
  formatDuration,
  formatQualityBadge,
  formatSourceLabel,
  type ChatEntry,
} from "../types/room";
import {
  apiPausePlayback,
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
 * - `!play`, `!skip`, `!pause`, `!resume` : envoyés au backend Rust autoritaire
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
        "Commandes disponibles (préfixes ! ou m!)",
        [
          "!play <URL ou recherche> — Ajoute YouTube, SoundCloud ou lien Spotify",
          "!skip — Passe votre morceau ou lance un vote de majorité stricte",
          "!pause / !resume — Met en pause ou reprend pour tout le salon",
          "!queue — Affiche la file d'attente (local)",
          "!np — Affiche le morceau en cours et son format réel (local)",
          "!help — Affiche cette aide (local uniquement)",
          "Glisser-déposer — Partage un fichier audio bit-exact via Iroh",
        ].join("\n"),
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
          `▶ En cours : ${cur.title} — ${cur.artist} [${formatQualityBadge(cur.quality, cur.source)}]`,
        );
      }
      if (room.queue.length === 0) {
        lines.push("Aucun morceau en attente dans la file.");
      } else {
        room.queue.forEach((t, idx) => {
          lines.push(
            `${idx + 1}. ${t.title} — ${t.artist} (${formatDuration(t.duration_ms)}) · ${t.added_by_name}`,
          );
        });
      }
      pushLocalCard(
        "queue_local",
        `File d'attente (${room.queue.length} à venir)`,
        lines.join("\n"),
      );
      return;
    }

    case "np": {
      const current = store.room?.playback.current_track;
      if (!current) {
        pushLocalCard("np_local", "Aucun morceau en cours de lecture.");
        return;
      }
      const badge = formatQualityBadge(current.quality, current.source);
      const src = formatSourceLabel(current.source);
      pushLocalCard(
        "np_local",
        `${current.title} — ${current.artist}`,
        `Format : ${badge} · Source : ${src} · Ajouté par ${current.added_by_name}`,
      );
      return;
    }

    case "play": {
      if (!cmd.args) {
        store.showToast("Usage : !play <URL ou recherche>", "error");
        return;
      }
      await apiSendChatMessage(trimmed);
      await apiRequestPlay(cmd.args);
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
        `Commande inconnue : !${cmd.name}`,
        "Tapez !help pour voir la liste des commandes.",
      );
    }
  }
}
