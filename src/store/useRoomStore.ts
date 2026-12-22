import { create } from "zustand";
import type {
  AudioDeviceInfo,
  ChatEntry,
  P2pStatus,
  RoomState,
  YtDlpStatus,
} from "../types/room";

export type RightPanelTab = "chat" | "queue";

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
  messages: ChatEntry[];
  activeTab: RightPanelTab;
  isDraggingFile: boolean;
  toast: ToastMessage | null;
  /** Horodatage local `performance.now()` du dernier snapshot position_ms reçu du backend. */
  positionAnchorMs: number;
  positionSyncedAt: number;

  applyRoomState: (state: RoomState) => void;
  setTicket: (ticket: string | null) => void;
  setP2pStatus: (status: P2pStatus) => void;
  setDevices: (devices: AudioDeviceInfo[]) => void;
  setSelectedDeviceId: (id: string) => void;
  setVolume: (volume: number) => void;
  setYtDlpStatus: (status: YtDlpStatus) => void;
  appendMessage: (entry: ChatEntry) => void;
  clearMessages: () => void;
  setActiveTab: (tab: RightPanelTab) => void;
  setIsDraggingFile: (dragging: boolean) => void;
  showToast: (text: string, tone?: "info" | "success" | "error") => void;
  clearToast: () => void;
  resetSession: () => void;
}

const MAX_CHAT_HISTORY = 200;
let toastCounter = 0;

export const useRoomStore = create<RoomStoreState>((set) => ({
  inRoom: false,
  room: null,
  ticket: null,
  p2pStatus: "disconnected",
  devices: [],
  selectedDeviceId: "default",
  volume: 0.85,
  ytdlpStatus: null,
  messages: [],
  activeTab: "chat",
  isDraggingFile: false,
  toast: null,
  positionAnchorMs: 0,
  positionSyncedAt: 0,

  applyRoomState: (roomState) => {
    const active = roomState.room_name.trim().length > 0;
    set({
      inRoom: active,
      room: active ? roomState : null,
      positionAnchorMs: roomState.playback.position_ms,
      positionSyncedAt: performance.now(),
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
  setIsDraggingFile: (isDraggingFile) => set({ isDraggingFile }),

  showToast: (text, tone = "info") => {
    toastCounter += 1;
    set({ toast: { id: toastCounter, text, tone } });
  },

  clearToast: () => set({ toast: null }),

  resetSession: () =>
    set({
      inRoom: false,
      room: null,
      ticket: null,
      p2pStatus: "disconnected",
      messages: [],
      isDraggingFile: false,
      positionAnchorMs: 0,
      positionSyncedAt: 0,
    }),
}));
