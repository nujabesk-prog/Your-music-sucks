import { useEffect } from "react";
import { AudioModal } from "./components/AudioModal";
import { ChannelsRail } from "./components/ChannelsRail";
import { DropOverlay } from "./components/DropOverlay";
import { FolderPicker } from "./components/FolderPicker";
import { KeepTracksPrompt } from "./components/KeepTracksPrompt";
import { Lobby } from "./components/Lobby";
import { RightPanel } from "./components/RightPanel";
import { SettingsModal } from "./components/SettingsModal";
import { TopBar } from "./components/TopBar";
import { VinylStage } from "./components/VinylStage";
import { useNarrowWindow } from "./lib/useNarrowWindow";
import { useTrackNamesSync } from "./lib/trackNames";
import { currentLanguage, errorText, t } from "./lib/i18n";
import {
  apiAddLocalFile,
  apiFindNewVersion,
  apiGetFavorites,
  apiGetSavedChannels,
  apiGetUserSettings,
  apiListAudioDevices,
  apiPausePlayback,
  apiRequestSkip,
  apiResumePlayback,
  apiTogglePlayPause,
  isSupportedAudioPath,
  subscribeBackendEvents,
} from "./lib/tauri";
import { useRoomStore } from "./store/useRoomStore";

function ToastBanner() {
  const toast = useRoomStore((s) => s.toast);
  const clearToast = useRoomStore((s) => s.clearToast);

  useEffect(() => {
    if (!toast) return;
    const timer = window.setTimeout(clearToast, 3200);
    return () => window.clearTimeout(timer);
  }, [toast, clearToast]);

  if (!toast) return null;

  const toneClass =
    toast.tone === "success"
      ? "border-emerald-500/35 bg-emerald-950/90 text-emerald-100"
      : toast.tone === "error"
        ? "border-rose-500/35 bg-rose-950/90 text-rose-100"
        : "border-white/[0.12] bg-raised/95 text-zinc-100";

  return (
    <div className="toast pointer-events-none fixed bottom-5 left-1/2 z-50 w-max max-w-[calc(100vw-1rem)] -translate-x-1/2">
      <div
        className={`rounded-lg border px-4 py-2 text-xs shadow-lg ${toneClass}`}
      >
        {toast.text}
      </div>
    </div>
  );
}

function App() {
  const inRoom = useRoomStore((s) => s.inRoom);
  const isDraggingFile = useRoomStore((s) => s.isDraggingFile);
  const plainMode = useRoomStore((s) => s.settings.plain_mode);

  const panelOpen = useRoomStore((s) => s.panelOpen);
  const panelShown = !useNarrowWindow() || panelOpen;

  const theme = useRoomStore((s) => s.settings.theme);
  useTrackNamesSync();

  // Les effets retirés par le mode sobre et l'apparence des thèmes sont dans `index.css`.
  // Le thème rétro n'a aucun de ces effets.
  useEffect(() => {
    const root = document.documentElement;
    root.toggleAttribute("data-plain", plainMode || theme === "retro");
    root.dataset.theme = theme;
  }, [plainMode, theme]);

  // Changer de langue réaffiche App et tous ses enfants : `t()` y lit la nouvelle langue.
  useRoomStore((s) => s.settings.language);
  const language = currentLanguage();
  useEffect(() => {
    document.documentElement.lang = language;
  }, [language]);

  // Abonnement unique aux événements backend Tauri + nettoyage garanti au démontage.
  useEffect(() => {
    const store = useRoomStore.getState();

    const unlistenAll = subscribeBackendEvents({
      onRoomState: (state) => useRoomStore.getState().applyRoomState(state),
      onTicket: (ticket) => useRoomStore.getState().setTicket(ticket),
      onP2pStatus: (status) => useRoomStore.getState().setP2pStatus(status),
      onChatMessage: (entry) => useRoomStore.getState().appendMessage(entry),
      onDirectoryRooms: (rooms) =>
        useRoomStore.getState().setPublicRooms(rooms),
      onCoverReady: (trackId) =>
        useRoomStore.getState().markCoverReady(trackId),
      onOsMediaAction: (action) => {
        if (!useRoomStore.getState().inRoom) return;
        if (action === "play") void apiResumePlayback().catch(() => {});
        else if (action === "pause") void apiPausePlayback().catch(() => {});
        else if (action === "toggle") void apiTogglePlayPause().catch(() => {});
        else if (action === "next") void apiRequestSkip().catch(() => {});
      },
      onDragEnter: () => {
        if (useRoomStore.getState().inRoom) {
          useRoomStore.getState().setIsDraggingFile(true);
        }
      },
      onDragLeave: () => useRoomStore.getState().setIsDraggingFile(false),
      onFilesDropped: (paths) => {
        const current = useRoomStore.getState();
        if (!current.inRoom) return;
        const audioPaths = paths.filter(isSupportedAudioPath);
        if (audioPaths.length === 0) {
          current.showToast(t("Aucun fichier audio pris en charge détecté"), "error");
          return;
        }
        for (const path of audioPaths) {
          void apiAddLocalFile(path).catch((err) => {
            useRoomStore.getState().showToast(errorText(err), "error");
          });
        }
      },
    });

    // Chargement initial : sorties cpal, réglages, carnet de salons & favoris
    void apiGetUserSettings()
      .then((settings) => {
        store.setSettings(settings);
        store.setVolume(settings.volume_percent / 100);
        store.setSelectedDeviceId(settings.output_device ?? "default");
      })
      .catch(() => {})
      .then(apiListAudioDevices)
      .then((devices) => store.setDevices(devices))
      .catch(() => {});

    void apiGetSavedChannels()
      .then((channels) => store.setSavedChannels(channels))
      .catch(() => {});

    void apiGetFavorites()
      .then((favs) => store.setFavorites(favs))
      .catch(() => {});

    void apiFindNewVersion()
      .then((version) => store.setNewVersion(version))
      .catch(() => {});

    return () => {
      unlistenAll();
    };
  }, []);

  return (
    <>
      {inRoom ? (
        <div className="flex h-screen w-screen flex-col overflow-hidden bg-ground text-zinc-100">
          <TopBar />
          <div className="flex min-h-0 flex-1 overflow-hidden">
            <ChannelsRail />
            {/* Sous 760 px de large, le panneau ouvert prend la place de la platine. */}
            <div
              className={`stage-frame flex min-w-0 flex-1 ${panelShown ? "max-[760px]:hidden" : ""}`}
            >
              <VinylStage />
            </div>
            <RightPanel shown={panelShown} />
          </div>
        </div>
      ) : (
        <Lobby />
      )}

      {isDraggingFile && <DropOverlay />}
      <SettingsModal />
      <AudioModal />
      <KeepTracksPrompt />
      <FolderPicker />
      <ToastBanner />
    </>
  );
}

export default App;
