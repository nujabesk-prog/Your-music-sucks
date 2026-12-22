import { useEffect } from "react";
import { DropOverlay } from "./components/DropOverlay";
import { Lobby } from "./components/Lobby";
import { RightPanel } from "./components/RightPanel";
import { TopBar } from "./components/TopBar";
import { VinylStage } from "./components/VinylStage";
import {
  apiAddLocalFile,
  apiGetYtDlpStatus,
  apiListAudioDevices,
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
        : "border-white/[0.12] bg-[#171A22]/95 text-zinc-100";

  return (
    <div className="pointer-events-none fixed bottom-5 left-1/2 z-50 -translate-x-1/2">
      <div
        className={`rounded-lg border px-4 py-2 font-mono text-xs shadow-2xl backdrop-blur-md ${toneClass}`}
      >
        {toast.text}
      </div>
    </div>
  );
}

function App() {
  const inRoom = useRoomStore((s) => s.inRoom);
  const isDraggingFile = useRoomStore((s) => s.isDraggingFile);

  // Abonnement unique aux événements backend Tauri + nettoyage garanti au démontage.
  useEffect(() => {
    const store = useRoomStore.getState();

    const unlistenAll = subscribeBackendEvents({
      onRoomState: (state) => useRoomStore.getState().applyRoomState(state),
      onTicket: (ticket) => useRoomStore.getState().setTicket(ticket),
      onP2pStatus: (status) => useRoomStore.getState().setP2pStatus(status),
      onChatMessage: (entry) => useRoomStore.getState().appendMessage(entry),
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
          current.showToast("Aucun fichier audio pris en charge détecté", "error");
          return;
        }
        for (const path of audioPaths) {
          void apiAddLocalFile(path).catch((err) => {
            const msg = err instanceof Error ? err.message : String(err);
            useRoomStore.getState().showToast(msg, "error");
          });
        }
      },
    });

    // Chargement initial des périphériques audio et du statut yt-dlp
    void apiListAudioDevices()
      .then((devices) => store.setDevices(devices))
      .catch(() => {});

    void apiGetYtDlpStatus()
      .then((status) => store.setYtDlpStatus(status))
      .catch(() => {});

    return () => {
      unlistenAll();
    };
  }, []);

  return (
    <>
      {inRoom ? (
        <div className="flex h-screen w-screen flex-col overflow-hidden bg-[#0B0C10] text-zinc-100">
          <TopBar />
          <div className="flex min-h-0 flex-1 overflow-hidden">
            <VinylStage />
            <RightPanel />
          </div>
        </div>
      ) : (
        <Lobby />
      )}

      {isDraggingFile && <DropOverlay />}
      <ToastBanner />
    </>
  );
}

export default App;
