import { useEffect, useRef } from "react";
import { useRoomStore } from "../store/useRoomStore";
import { formatDuration } from "../types/room";
import { errorText, t } from "./i18n";
import { useLive } from "./useLive";
import {
  apiAddLocalFile,
  apiEndLive,
  apiSeekTrack,
  apiSetVolume,
  apiUpdateUserSettings,
  openAudioFileDialog,
} from "./tauri";
import { useTrackCover } from "./useTrackCover";

/**
 * État et commandes de la platine, communs à tous les thèmes. La position de lecture passe
 * par les refs : `--pos` (de 0 à 1) sur le curseur, et la largeur de `fillRef` s'il est posé.
 */
export function useStage() {
  const room = useRoomStore((s) => s.room);
  const volume = useRoomStore((s) => s.volume);
  const setVolume = useRoomStore((s) => s.setVolume);
  const savedVolume = useRoomStore((s) => s.settings.volume_percent / 100);
  const showToast = useRoomStore((s) => s.showToast);

  const fillRef = useRef<HTMLDivElement | null>(null);
  const elapsedRef = useRef<HTMLSpanElement | null>(null);
  const scrubberRef = useRef<HTMLInputElement | null>(null);
  const volumeRef = useRef<HTMLInputElement | null>(null);

  const playback = room?.playback;
  const track = playback?.current_track ?? null;
  const isPlaying = playback?.status === "playing";
  const isBuffering = playback?.status === "buffering";
  const durationMs = track?.duration_ms ?? 0;
  const isLive = Boolean(track?.live);

  // Mise à jour de la barre de progression sans re-render React.
  useEffect(() => {
    const syncDom = (posMs: number) => {
      const longest = isLive ? Infinity : durationMs;
      const clamped = Math.max(0, Math.min(posMs, longest));
      const pct = durationMs > 0 ? (clamped / durationMs) * 100 : 0;
      if (fillRef.current) {
        fillRef.current.style.width = `${pct}%`;
      }
      if (scrubberRef.current) {
        scrubberRef.current.value = String(isLive ? 0 : Math.round(clamped));
        scrubberRef.current.style.setProperty("--pos", String(pct / 100));
      }
      if (elapsedRef.current) {
        elapsedRef.current.textContent = formatDuration(clamped);
      }
    };

    const { positionAnchorMs, positionSyncedAt } = useRoomStore.getState();
    syncDom(positionAnchorMs);

    if (!isPlaying || (durationMs <= 0 && !isLive)) {
      return;
    }

    // Une mise à jour à chaque seconde affichée : chaque retouche redessine la fenêtre.
    let timer = 0;
    const tick = () => {
      const posMs = positionAnchorMs + performance.now() - positionSyncedAt;
      syncDom(posMs);
      timer = window.setTimeout(tick, 1000 - (Math.max(0, posMs) % 1000));
    };
    tick();
    return () => window.clearTimeout(timer);
  }, [
    isPlaying,
    durationMs,
    isLive,
    playback?.position_ms,
    playback?.starts_in_ms,
    track?.id,
  ]);

  const peerCount = room ? Object.keys(room.peers).length : 0;
  const skipRequired = peerCount > 0 ? Math.floor(peerCount / 2) + 1 : 1;
  const skipVotes = room?.skip_votes.length ?? 0;

  const live = useLive();
  /** Termine le live ; `null` pour les autres membres, qui votent avec Skip. */
  const endLive = live?.canEnd
    ? () => apiEndLive().catch((err) => showToast(errorText(err), "error"))
    : null;

  const coverUrl = useTrackCover(track);
  const statusLabel = isBuffering
    ? t("Synchronisation…")
    : isPlaying
      ? t("Lecture synchronisée")
      : track
        ? t("En pause")
        : t("Platine en attente");

  const handleOpenFiles = async () => {
    try {
      const paths = await openAudioFileDialog();
      if (!paths || paths.length === 0) return;
      for (const path of paths) {
        await apiAddLocalFile(path);
      }
    } catch (err) {
      showToast(errorText(err), "error");
    }
  };

  // Retient le volume une fois le curseur relâché : l'événement natif `change`, alors que
  // le `onChange` de React se déclenche à chaque cran.
  useEffect(() => {
    const slider = volumeRef.current;
    if (!slider) return;
    const saveVolume = () => {
      const volume_percent = Math.round(Number(slider.value) * 100);
      if (volume_percent === 0) return;
      const store = useRoomStore.getState();
      const next = { ...store.settings, volume_percent };
      store.setSettings(next);
      void apiUpdateUserSettings(next).catch((err) =>
        store.showToast(errorText(err), "error"),
      );
    };
    slider.addEventListener("change", saveVolume);
    return () => slider.removeEventListener("change", saveVolume);
  }, []);

  const handleVolumeChange = (nextVol: number) => {
    setVolume(nextVol);
    void apiSetVolume(nextVol);
  };

  const toggleMute = () => handleVolumeChange(volume > 0 ? 0 : savedVolume);

  const handleSeek = (nextMs: number) => {
    if (!track) return;
    scrubberRef.current?.style.setProperty(
      "--pos",
      String(nextMs / Math.max(1, durationMs)),
    );
    void apiSeekTrack(nextMs);
  };

  return {
    room,
    track,
    coverUrl,
    isPlaying,
    statusLabel,
    live,
    endLive,
    durationMs,
    skipVotes,
    skipRequired,
    volume,
    fillRef,
    elapsedRef,
    scrubberRef,
    volumeRef,
    handleOpenFiles,
    handleVolumeChange,
    toggleMute,
    handleSeek,
  };
}
