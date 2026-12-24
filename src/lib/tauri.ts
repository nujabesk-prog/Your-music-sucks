import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import { t } from "./i18n";
import type {
  AudioDeviceInfo,
  ChatEntry,
  FavoriteTrack,
  FolderListing,
  P2pStatus,
  Place,
  PublicRoomAnnouncement,
  QueueEdit,
  QueueMode,
  RoomSessionSnapshot,
  RoomState,
  SavedChannel,
  Track,
  TrackName,
  LastfmStatus,
  UserSettings,
  YtDlpStatus,
} from "../types/room";

export const AUDIO_EXTENSIONS = [
  "flac",
  "wav",
  "aiff",
  "aif",
  "alac",
  "m4a",
  "mp3",
  "ogg",
  "opus",
  "aac",
];

export function isSupportedAudioPath(path: string): boolean {
  const dot = path.lastIndexOf(".");
  if (dot < 0) return false;
  const ext = path.slice(dot + 1).toLowerCase();
  return AUDIO_EXTENSIONS.includes(ext);
}

export async function apiCreateRoom(
  roomName: string,
  username: string,
  isPublic = false,
  password?: string,
): Promise<RoomSessionSnapshot> {
  return invoke<RoomSessionSnapshot>("create_room", {
    roomName,
    username,
    isPublic,
    password: password?.trim() ? password.trim() : null,
  });
}

export async function apiJoinRoom(
  ticket: string,
  username: string,
  password?: string,
): Promise<RoomSessionSnapshot> {
  return invoke<RoomSessionSnapshot>("join_room", {
    ticket,
    username,
    password: password?.trim() ? password.trim() : null,
  });
}

export async function apiReopenRoom(
  channelId: string,
  username: string,
  password?: string,
): Promise<RoomSessionSnapshot> {
  return invoke<RoomSessionSnapshot>("reopen_room", {
    channelId,
    username,
    password: password?.trim() ? password.trim() : null,
  });
}

export async function apiLeaveRoom(): Promise<void> {
  return invoke("leave_room");
}

export async function apiSendChatMessage(content: string): Promise<void> {
  return invoke("send_chat_message", { content });
}

export async function apiRequestPlay(query: string): Promise<void> {
  return invoke("request_play", { query });
}

export async function apiAddLocalFile(path: string): Promise<void> {
  return invoke("add_local_file", { path });
}

export async function apiReplayTrack(track: Track): Promise<void> {
  return invoke("replay_track", { track });
}

export async function apiReplayFavorite(favoriteId: string): Promise<void> {
  return invoke("replay_favorite", { favoriteId });
}

function detectImageMime(bytes: Uint8Array): string | null {
  if (bytes.length >= 3 && bytes[0] === 0xff && bytes[1] === 0xd8 && bytes[2] === 0xff) {
    return "image/jpeg";
  }
  if (
    bytes.length >= 8 &&
    bytes[0] === 0x89 &&
    bytes[1] === 0x50 &&
    bytes[2] === 0x4e &&
    bytes[3] === 0x47 &&
    bytes[4] === 0x0d &&
    bytes[5] === 0x0a &&
    bytes[6] === 0x1a &&
    bytes[7] === 0x0a
  ) {
    return "image/png";
  }
  if (
    bytes.length >= 12 &&
    bytes[0] === 0x52 &&
    bytes[1] === 0x49 &&
    bytes[2] === 0x46 &&
    bytes[3] === 0x46 &&
    bytes[8] === 0x57 &&
    bytes[9] === 0x45 &&
    bytes[10] === 0x42 &&
    bytes[11] === 0x50
  ) {
    return "image/webp";
  }
  return null;
}

export async function apiGetTrackCover(trackId: string): Promise<Blob | null> {
  try {
    const buffer = await invoke<ArrayBuffer>("get_track_cover", { trackId });
    if (!(buffer instanceof ArrayBuffer) || buffer.byteLength === 0) {
      return null;
    }
    const bytes = new Uint8Array(buffer);
    const mime = detectImageMime(bytes);
    if (!mime) {
      return null;
    }
    return new Blob([bytes], { type: mime });
  } catch {
    return null;
  }
}

/** Enregistre un morceau dans le dossier choisi et retourne le nom du fichier. */
export async function apiSaveTrack(
  trackId: string,
  artist: string,
  title: string,
): Promise<string> {
  return invoke<string>("save_track", { trackId, artist, title });
}

export type HistoryFormat = "txt" | "json";

/** Enregistre la liste des morceaux joués dans le dossier choisi et retourne le nom du fichier. */
export async function apiSaveHistory(
  date: string,
  room: string,
  format: HistoryFormat,
  text: string,
): Promise<string> {
  return invoke<string>("save_history", { date, room, format, text });
}

export async function apiTogglePlayPause(): Promise<void> {
  return invoke("toggle_play_pause");
}

export async function apiPausePlayback(): Promise<void> {
  return invoke("pause_playback");
}

export async function apiResumePlayback(): Promise<void> {
  return invoke("resume_playback");
}

export async function apiRequestSkip(): Promise<void> {
  return invoke("request_skip");
}

/** Met un live dans la queue ; il commence `delaySecs` secondes après le début de son tour. */
export async function apiRequestLive(delaySecs: number): Promise<void> {
  return invoke("request_live", { delaySecs });
}

export async function apiEndLive(): Promise<void> {
  return invoke("end_live");
}

/** Sans effet si l'utilisateur n'est pas l'hôte. */
export async function apiSetQueueMode(mode: QueueMode): Promise<void> {
  return invoke("set_queue_mode", { mode });
}

/** Un invité envoie sa demande à l'hôte : la file change quand celui-ci l'a acceptée. */
export async function apiEditQueue(edit: QueueEdit): Promise<void> {
  return invoke("edit_queue", { edit });
}

export async function apiSeekTrack(positionMs: number): Promise<void> {
  return invoke("seek_track", {
    positionMs: Math.max(0, Math.round(positionMs)),
  });
}

export async function apiSetVolume(volume: number): Promise<number> {
  return invoke<number>("set_volume", { volume });
}

export async function apiListAudioDevices(): Promise<AudioDeviceInfo[]> {
  return invoke<AudioDeviceInfo[]>("list_audio_devices");
}

export async function apiSelectAudioDevice(deviceId: string): Promise<void> {
  return invoke("select_audio_device", { deviceId });
}

/** Entrées son utilisables pour un live. */
export async function apiListInputDevices(): Promise<AudioDeviceInfo[]> {
  return invoke<AudioDeviceInfo[]>("list_input_devices");
}

/** Ouvre l'entrée choisie pour en lire le niveau. S'arrête seul si plus personne ne le lit. */
export async function apiStartInputTest(): Promise<void> {
  return invoke("start_input_test");
}

export async function apiStopInputTest(): Promise<void> {
  return invoke("stop_input_test");
}

/** Niveau de l'entrée depuis la lecture précédente, de 0 à 1. */
export async function apiGetInputLevel(): Promise<number> {
  return invoke<number>("get_input_level");
}

export async function apiGetYtDlpStatus(): Promise<YtDlpStatus> {
  return invoke<YtDlpStatus>("get_ytdlp_status");
}

/** Numéro de la dernière version publiée, ou `null` si l'app est à jour ou n'a pas pu vérifier. */
export async function apiFindNewVersion(): Promise<string | null> {
  return invoke<string | null>("find_new_version");
}

export async function apiGetSavedChannels(): Promise<SavedChannel[]> {
  return invoke<SavedChannel[]>("get_saved_channels");
}

export async function apiDeleteSavedChannel(
  channelId: string,
): Promise<SavedChannel[]> {
  return invoke<SavedChannel[]>("delete_saved_channel", { channelId });
}

export async function apiGetFavorites(): Promise<FavoriteTrack[]> {
  return invoke<FavoriteTrack[]>("get_favorites");
}

export async function apiToggleFavorite(
  track: FavoriteTrack,
): Promise<[boolean, FavoriteTrack[]]> {
  return invoke<[boolean, FavoriteTrack[]]>("toggle_favorite", { track });
}

/** Nom nettoyé de chaque morceau ; `null` s'il faut garder le titre d'origine. */
export async function apiGetShownNames(
  tracks: Track[],
): Promise<(TrackName | null)[]> {
  return invoke<(TrackName | null)[]>("get_shown_names", { tracks });
}

export async function apiGetLastfmStatus(): Promise<LastfmStatus> {
  return invoke<LastfmStatus>("get_lastfm_status");
}

/** Ouvre la page d'autorisation de last.fm ; la suite arrive par `onLastfmStatus`. */
export async function apiConnectLastfm(): Promise<LastfmStatus> {
  return invoke<LastfmStatus>("connect_lastfm");
}

export async function apiCancelLastfmConnection(): Promise<LastfmStatus> {
  return invoke<LastfmStatus>("cancel_lastfm_connection");
}

export async function apiDisconnectLastfm(): Promise<LastfmStatus> {
  return invoke<LastfmStatus>("disconnect_lastfm");
}

/** Pages web que l'app sait ouvrir ; leurs adresses sont dans `commands.rs`. */
export type Page =
  | "repository"
  | "issues"
  | "pull_requests"
  | "latest_release"
  | "license"
  | "third_party_licenses"
  | "kde";

/** Ouvre une page dans le navigateur de l'utilisateur. */
export async function apiOpenPage(page: Page): Promise<void> {
  return invoke("open_page", { page });
}

/** Suit l'état de last.fm. Retourne la fonction de désabonnement. */
export function onLastfmStatus(
  handler: (status: LastfmStatus) => void,
): () => void {
  const listening = listen<LastfmStatus>("lastfm:status-updated", (event) =>
    handler(event.payload),
  );
  return () => {
    void listening.then((unlisten) => unlisten()).catch(() => {});
  };
}

export async function apiGetUserSettings(): Promise<UserSettings> {
  return invoke<UserSettings>("get_user_settings");
}

export async function apiUpdateUserSettings(
  settings: UserSettings,
): Promise<UserSettings> {
  return invoke<UserSettings>("update_user_settings", { settings });
}

/** Efface toutes les données de l'app, qui se ferme. */
export async function apiEraseAllData(): Promise<void> {
  return invoke("erase_all_data");
}

export async function apiStartPublicDirectory(): Promise<
  PublicRoomAnnouncement[]
> {
  return invoke<PublicRoomAnnouncement[]>("start_public_directory");
}

export async function apiStopPublicDirectory(): Promise<void> {
  return invoke("stop_public_directory");
}

export async function apiListPublicRooms(): Promise<PublicRoomAnnouncement[]> {
  return invoke<PublicRoomAnnouncement[]>("list_public_rooms");
}

export async function openAudioFileDialog(): Promise<string[] | null> {
  const selected = await open({
    multiple: true,
    title: t("Ajouter des fichiers audio au salon"),
    filters: [
      {
        name: "Audio (FLAC, WAV, AIFF, MP3, OGG, Opus, AAC)",
        extensions: AUDIO_EXTENSIONS,
      },
    ],
  });

  if (!selected) return null;
  return Array.isArray(selected) ? selected : [selected];
}

/** Sous-dossiers de `path`, ou du dossier de départ par défaut avec `null`. */
export async function apiListFolders(
  path: string | null,
): Promise<FolderListing> {
  return invoke<FolderListing>("list_folders", { path });
}

export async function apiListPlaces(): Promise<Place[]> {
  return invoke<Place[]>("list_places");
}

/** Crée un dossier et retourne son chemin. */
export async function apiCreateFolder(
  parent: string,
  name: string,
): Promise<string> {
  return invoke<string>("create_folder", { parent, name });
}

/** Fenêtre de choix de dossier du système, proposée depuis celle de l'application. */
export async function openSystemFolderDialog(): Promise<string | null> {
  return open({
    directory: true,
    title: t("Choisir le dossier où enregistrer les morceaux"),
  });
}

export type OsMediaAction = "play" | "pause" | "toggle" | "next";

export interface BackendEventHandlers {
  onRoomState: (state: RoomState) => void;
  onTicket: (ticket: string | null) => void;
  onP2pStatus: (status: P2pStatus) => void;
  onChatMessage: (entry: ChatEntry) => void;
  onDirectoryRooms: (rooms: PublicRoomAnnouncement[]) => void;
  onCoverReady?: (trackId: string) => void;
  onOsMediaAction: (action: OsMediaAction) => void;
  onDragEnter: () => void;
  onDragLeave: () => void;
  onFilesDropped: (paths: string[]) => void;
}

/**
 * Abonne proprement tous les listeners Tauri en un seul point.
 * Nettoie tous les `unlisten()` au démontage (compatible React 19 StrictMode).
 */
export function subscribeBackendEvents(
  handlers: BackendEventHandlers,
): () => void {
  let disposed = false;
  const unlisteners: UnlistenFn[] = [];

  const register = async (promise: Promise<UnlistenFn>) => {
    try {
      const fn = await promise;
      if (disposed) {
        fn();
      } else {
        unlisteners.push(fn);
      }
    } catch {
      // Hors contexte Tauri (ex: prévisualisation navigateur Vite seule)
    }
  };

  void register(
    listen<RoomState>("room:state-updated", (event) => {
      handlers.onRoomState(event.payload);
    }),
  );

  void register(
    listen<string | null>("room:ticket-updated", (event) => {
      handlers.onTicket(event.payload);
    }),
  );

  void register(
    listen<P2pStatus>("p2p:status-updated", (event) => {
      handlers.onP2pStatus(event.payload);
    }),
  );

  void register(
    listen<ChatEntry>("chat:message", (event) => {
      handlers.onChatMessage(event.payload);
    }),
  );

  void register(
    listen<PublicRoomAnnouncement[]>("directory:rooms-updated", (event) => {
      handlers.onDirectoryRooms(event.payload);
    }),
  );

  void register(
    listen<string>("track:cover-ready", (event) => {
      handlers.onCoverReady?.(event.payload);
    }),
  );

  void register(
    listen<OsMediaAction>("media:os-action", (event) => {
      handlers.onOsMediaAction(event.payload);
    }),
  );

  void register(
    getCurrentWebview().onDragDropEvent((event) => {
      const payload = event.payload;
      if (payload.type === "enter" || payload.type === "over") {
        handlers.onDragEnter();
      } else if (payload.type === "leave") {
        handlers.onDragLeave();
      } else if (payload.type === "drop") {
        handlers.onDragLeave();
        handlers.onFilesDropped(payload.paths);
      }
    }),
  );

  return () => {
    disposed = true;
    for (const unlisten of unlisteners) {
      unlisten();
    }
    unlisteners.length = 0;
  };
}
