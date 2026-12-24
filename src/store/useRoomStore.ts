import { create } from "zustand";
import {
  formatBadge,
  type AudioDeviceInfo,
  type ChatEntry,
  type FavoriteTrack,
  type FolderRequest,
  type P2pStatus,
  type PublicRoomAnnouncement,
  type RoomState,
  type SavedChannel,
  type SessionHistoryItem,
  type TrackName,
  type UserSettings,
  type YtDlpStatus,
} from "../types/room";

export type RightPanelTab = "chat" | "queue" | "history";

interface ToastMessage {
  id: number;
  text: string;
  tone: "info" | "success" | "error";
}

interface RoomStoreState {
  inRoom: boolean;
  room: RoomState | null;
  ticket: string | null;
  p2pStatus: P2pStatus;
  devices: AudioDeviceInfo[];
  selectedDeviceId: string;
  volume: number;
  ytdlpStatus: YtDlpStatus | null;
  /** Version plus récente à annoncer à l'accueil ; `null` : rien à annoncer. */
  newVersion: string | null;
  settings: UserSettings;
  savedChannels: SavedChannel[];
  publicRooms: PublicRoomAnnouncement[];
  favorites: FavoriteTrack[];
  sessionHistory: SessionHistoryItem[];
  messages: ChatEntry[];
  activeTab: RightPanelTab;
  /** Fenêtre étroite seulement : ailleurs, le panneau reste toujours affiché. */
  panelOpen: boolean;
  isDraggingFile: boolean;
  settingsOpen: boolean;
  /** Fenêtre de l'entrée et de la sortie son, ouverte sur l'une ou l'autre. */
  audioPanel: "input" | "output" | null;
  folderRequest: FolderRequest | null;
  toast: ToastMessage | null;
  /** Négatif avant le début d'un live. */
  positionAnchorMs: number;
  positionSyncedAt: number;
  coverReadyVersions: Record<string, number>;
  /** Noms nettoyés, par morceau ; `null` : garder le titre d'origine. */
  trackNames: Record<string, TrackName | null>;

  applyRoomState: (state: RoomState) => void;
  setTicket: (ticket: string | null) => void;
  setP2pStatus: (status: P2pStatus) => void;
  setDevices: (devices: AudioDeviceInfo[]) => void;
  setSelectedDeviceId: (id: string) => void;
  setVolume: (volume: number) => void;
  setYtDlpStatus: (status: YtDlpStatus) => void;
  setNewVersion: (version: string | null) => void;
  setSettings: (settings: UserSettings) => void;
  setSavedChannels: (channels: SavedChannel[]) => void;
  setPublicRooms: (rooms: PublicRoomAnnouncement[]) => void;
  setFavorites: (favorites: FavoriteTrack[]) => void;
  appendMessage: (entry: ChatEntry) => void;
  clearMessages: () => void;
  setActiveTab: (tab: RightPanelTab) => void;
  setPanelOpen: (open: boolean) => void;
  setIsDraggingFile: (dragging: boolean) => void;
  setSettingsOpen: (open: boolean) => void;
  setAudioPanel: (panel: "input" | "output" | null) => void;
  /** Ouvre la fenêtre de choix de dossier, ou la ferme avec `null`. */
  setFolderRequest: (request: FolderRequest | null) => void;
  showToast: (text: string, tone?: "info" | "success" | "error") => void;
  clearToast: () => void;
  markCoverReady: (trackId: string) => void;
  /** Ajoute des noms sans remplacer ceux déjà connus. */
  addTrackNames: (names: Record<string, TrackName | null>) => void;
  correctTrackName: (trackId: string, name: TrackName) => void;
  resetSession: () => void;
}

const MAX_CHAT_HISTORY = 200;
/** Assez pour une nuit entière : la liste exportée ne doit pas perdre son début. */
const MAX_TRACK_HISTORY = 500;
let toastCounter = 0;

export const useRoomStore = create<RoomStoreState>((set) => ({
  inRoom: false,
  room: null,
  ticket: null,
  p2pStatus: "disconnected",
  devices: [],
  selectedDeviceId: "default",
  volume: 1,
  ytdlpStatus: null,
  newVersion: null,
  settings: {
    privacy_relay_only: true,
    audio_normalization: false,
    online_cover_lookup: false,
    keep_tracks: false,
    save_folder: null,
    pinned_folders: [],
    plain_mode: false,
    username: null,
    language: null,
    theme: "modern",
    volume_percent: 100,
    input_device: null,
    input_channels: "stereo",
    monitor_input: false,
    output_device: null,
    ytdlp_notice_hidden: true,
  },
  savedChannels: [],
  publicRooms: [],
  favorites: [],
  sessionHistory: [],
  messages: [],
  activeTab: "chat",
  panelOpen: false,
  isDraggingFile: false,
  settingsOpen: false,
  audioPanel: null,
  folderRequest: null,
  toast: null,
  positionAnchorMs: 0,
  positionSyncedAt: 0,
  coverReadyVersions: {},
  trackNames: {},

  applyRoomState: (roomState) => {
    const active = roomState.room_name.trim().length > 0;
    set((prev) => {
      let nextHistory = prev.sessionHistory;
      const cur = roomState.playback.current_track;
      if (active && cur && prev.sessionHistory[0]?.id !== cur.id) {
        const item: SessionHistoryItem = {
          id: cur.id,
          title: cur.title,
          artist: cur.artist,
          duration_ms: cur.duration_ms,
          quality_badge: formatBadge(cur),
          added_by_name: cur.added_by_name,
          cover_url: cur.cover_url,
          played_at: Math.floor(Date.now() / 1000),
          track: cur,
        };
        nextHistory = [
          item,
          ...prev.sessionHistory.filter((h) => h.id !== cur.id),
        ].slice(0, MAX_TRACK_HISTORY);
      }

      return {
        inRoom: active,
        room: active ? roomState : null,
        sessionHistory: nextHistory,
        positionAnchorMs:
          roomState.playback.position_ms - roomState.playback.starts_in_ms,
        positionSyncedAt: performance.now(),
      };
    });
  },

  setTicket: (ticket) => set({ ticket }),
  setP2pStatus: (p2pStatus) => set({ p2pStatus }),

  setDevices: (devices) =>
    set((prev) => {
      const hasCurrent = devices.some((d) => d.id === prev.selectedDeviceId);
      const fallback =
        devices.find((d) => d.is_default)?.id ?? devices[0]?.id ?? "default";
      return {
        devices,
        selectedDeviceId: hasCurrent ? prev.selectedDeviceId : fallback,
      };
    }),

  setSelectedDeviceId: (selectedDeviceId) => set({ selectedDeviceId }),
  setVolume: (volume) => set({ volume: Math.max(0, Math.min(1, volume)) }),
  setYtDlpStatus: (ytdlpStatus) => set({ ytdlpStatus }),
  setNewVersion: (newVersion) => set({ newVersion }),
  setSettings: (settings) => set({ settings }),
  setSavedChannels: (savedChannels) => set({ savedChannels }),
  setPublicRooms: (publicRooms) => set({ publicRooms }),
  setFavorites: (favorites) => set({ favorites }),

  appendMessage: (entry) =>
    set((prev) => {
      const next = [...prev.messages, entry];
      return {
        messages:
          next.length > MAX_CHAT_HISTORY
            ? next.slice(next.length - MAX_CHAT_HISTORY)
            : next,
      };
    }),

  clearMessages: () => set({ messages: [] }),
  setActiveTab: (activeTab) => set({ activeTab }),
  setPanelOpen: (panelOpen) => set({ panelOpen }),
  setIsDraggingFile: (isDraggingFile) => set({ isDraggingFile }),
  setSettingsOpen: (settingsOpen) => set({ settingsOpen }),
  setAudioPanel: (audioPanel) => set({ audioPanel }),

  setFolderRequest: (folderRequest) => set({ folderRequest }),

  showToast: (text, tone = "info") => {
    toastCounter += 1;
    set({ toast: { id: toastCounter, text, tone } });
  },

  clearToast: () => set({ toast: null }),

  markCoverReady: (trackId) =>
    set((prev) => ({
      coverReadyVersions: {
        ...prev.coverReadyVersions,
        [trackId]: (prev.coverReadyVersions[trackId] ?? 0) + 1,
      },
    })),

  addTrackNames: (names) =>
    set((prev) => ({ trackNames: { ...names, ...prev.trackNames } })),

  correctTrackName: (trackId, name) =>
    set((prev) => ({ trackNames: { ...prev.trackNames, [trackId]: name } })),

  resetSession: () =>
    set({
      inRoom: false,
      room: null,
      ticket: null,
      p2pStatus: "disconnected",
      messages: [],
      sessionHistory: [],
      isDraggingFile: false,
      positionAnchorMs: 0,
      positionSyncedAt: 0,
      coverReadyVersions: {},
      trackNames: {},
    }),
}));
