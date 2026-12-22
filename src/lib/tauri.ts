import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import type {
  AudioDeviceInfo,
  ChatEntry,
  FavoriteTrack,
  P2pStatus,
  PublicRoomAnnouncement,
  RoomSessionSnapshot,
  RoomState,
  SavedChannel,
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

export async function apiGetYtDlpStatus(): Promise<YtDlpStatus> {
  return invoke<YtDlpStatus>("get_ytdlp_status");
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

export async function apiGetUserSettings(): Promise<UserSettings> {
  return invoke<UserSettings>("get_user_settings");
}

export async function apiUpdateUserSettings(
  settings: UserSettings,
): Promise<UserSettings> {
  return invoke<UserSettings>("update_user_settings", { settings });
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
    title: "Ajouter des fichiers audio au salon",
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

export type OsMediaAction = "play" | "pause" | "toggle" | "next";

export interface BackendEventHandlers {
  onRoomState: (state: RoomState) => void;
  onTicket: (ticket: string | null) => void;
  onP2pStatus: (status: P2pStatus) => void;
  onChatMessage: (entry: ChatEntry) => void;
  onDirectoryRooms: (rooms: PublicRoomAnnouncement[]) => void;
  onAuthRejected: (reason: string) => void;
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
    listen<string>("room:auth-rejected", (event) => {
      handlers.onAuthRejected(event.payload);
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
