import { currentLanguage, errorText, t, tExact } from "./i18n";
import { chooseSaveFolder } from "./saveTrack";
import { apiSaveHistory, type HistoryFormat } from "./tauri";
import { useRoomStore } from "../store/useRoomStore";
import {
  formatLength,
  formatSourceLabel,
  type SessionHistoryItem,
} from "../types/room";

const pad = (n: number) => String(n).padStart(2, "0");

/**
 * Texte venu d'un autre membre, ramené sur une seule ligne : il ne doit pas pouvoir
 * ajouter une ligne, donc un lien, au fichier, ni en inverser l'affichage.
 */
function oneLine(text: string): string {
  return text
    .replace(/[\p{Cc}\p{Zl}\p{Zp}\p{Bidi_Control}]+/gu, " ")
    .trim();
}

/** Lien d'origine, réécrit par `URL` : jamais d'espace ni de retour à la ligne. */
function safeLink(item: SessionHistoryItem): string | null {
  const raw = item.track.source_url;
  if (!raw || !URL.canParse(raw)) return null;
  const url = new URL(raw);
  return url.protocol === "https:" ? url.href : null;
}

function describe(item: SessionHistoryItem) {
  const at = new Date(item.played_at * 1000);
  return {
    time: `${pad(at.getHours())}:${pad(at.getMinutes())}`,
    artist: oneLine(tExact(item.artist)),
    title: oneLine(item.title),
    addedBy: oneLine(item.added_by_name),
    source: tExact(formatSourceLabel(item.track)),
    link: safeLink(item),
  };
}

/** Texte à coller dans une discussion. Un fichier personnel n'a pas de lien. */
function toMessage(heading: string, played: SessionHistoryItem[]): string {
  const lines = played.map((item, index) => {
    const { time, artist, title, addedBy, source, link } = describe(item);
    return `${index + 1}. [${time}] ${artist} - ${title} (${formatLength(item.track)}) · ${addedBy}\n   ${link ?? source}`;
  });
  return `${heading}\n\n${lines.join("\n")}\n`;
}

/**
 * Liste que `yt-dlp -a` accepte telle quelle : il ignore les lignes en `#`.
 * Il refuse les liens Spotify : comme le fait l'app, on cherche alors le titre sur YouTube.
 */
function toYtDlpList(heading: string, played: SessionHistoryItem[]): string {
  const entries = played.map((item) => {
    const { time, artist, title, addedBy, source, link } = describe(item);
    const by = t("ajouté par {name}", { name: addedBy });
    const comment = `# [${time}] ${artist} - ${title} (${by})`;
    if (item.track.source === "spotify_resolved") {
      // yt-dlp coupe la ligne à un « # » précédé d'une espace.
      const search = `${title} ${artist}`.replaceAll("#", "");
      return `${comment}\n# ${link ?? source}\nytsearch1:${search}`;
    }
    return `${comment}\n${link ?? `# ${source}`}`;
  });
  return `# ${heading}\n# yt-dlp --no-playlist -x -a playlist.txt\n\n${entries.join("\n\n")}\n`;
}

function toJson(room: string, played: SessionHistoryItem[]): string {
  const tracks = played.map((item) => {
    const { artist, title, addedBy, link } = describe(item);
    return {
      played_at: new Date(item.played_at * 1000).toISOString(),
      artist,
      title,
      duration_ms: item.duration_ms,
      added_by: addedBy,
      source: item.track.live ? "live" : item.track.source,
      url: link,
    };
  });
  return `${JSON.stringify({ room, tracks }, null, 2)}\n`;
}

/** Liste prête à partager, du premier au dernier morceau ; `null` si rien n'a été joué. */
function exportedHistory(format: HistoryFormat | "message") {
  const { room, sessionHistory } = useRoomStore.getState();
  if (!room || sessionHistory.length === 0) return null;
  const played = [...sessionHistory].reverse();
  const name = oneLine(room.room_name);
  // La date du début : une soirée finit souvent après minuit.
  const start = new Date(played[0].played_at * 1000);
  const day = start.toLocaleDateString(currentLanguage(), { dateStyle: "long" });
  const heading = `${name} · ${day}`;
  return {
    count: played.length,
    room: name,
    date: `${start.getFullYear()}-${pad(start.getMonth() + 1)}-${pad(start.getDate())}`,
    text:
      format === "json"
        ? toJson(name, played)
        : format === "txt"
          ? toYtDlpList(heading, played)
          : toMessage(heading, played),
  };
}

export async function copyHistory(): Promise<void> {
  const list = exportedHistory("message");
  if (!list) return;
  const { showToast } = useRoomStore.getState();
  try {
    await navigator.clipboard.writeText(list.text);
    showToast(t("Liste copiée ({count})", { count: list.count }), "success");
  } catch {
    showToast(t("Impossible d'accéder au presse-papiers"), "error");
  }
}

/** Enregistre la liste, en demandant le dossier la première fois. */
export async function saveHistory(format: HistoryFormat): Promise<void> {
  const { settings, showToast } = useRoomStore.getState();
  try {
    if (!settings.save_folder && !(await chooseSaveFolder())) return;
    const list = exportedHistory(format);
    if (!list) return;
    const file = await apiSaveHistory(list.date, list.room, format, list.text);
    showToast(t("Enregistré : {file}", { file }), "success");
  } catch (err) {
    showToast(errorText(err), "error");
  }
}
