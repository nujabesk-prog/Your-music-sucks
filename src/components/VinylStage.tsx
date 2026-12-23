import { useEffect, useRef } from "react";
import { AsciiVinyl } from "./AsciiVinyl";
import {
  Disc3,
  Download,
  FolderPlus,
  Pause,
  Play,
  SkipForward,
  Volume2,
  VolumeX,
} from "./icons";
import { PanelToggles } from "./PanelToggles";
import { errorText, t, tExact } from "../lib/i18n";
import { saveTrack } from "../lib/saveTrack";
import { useTrackCover } from "../lib/useTrackCover";
import {
  apiAddLocalFile,
  apiRequestSkip,
  apiSeekTrack,
  apiSetVolume,
  apiTogglePlayPause,
  apiUpdateUserSettings,
  openAudioFileDialog,
} from "../lib/tauri";
import { useIsRetro } from "../lib/theme";
import { useRoomStore } from "../store/useRoomStore";
import {
  formatDuration,
  formatQualityBadge,
  isTrackLossless,
} from "../types/room";

/** Traits de la barre rétro : assez pour la remplir, l'excédent est masqué. */
const BAR_DONE = "=".repeat(120);
const BAR_LEFT = "-".repeat(120);

export function VinylStage() {
  const retro = useIsRetro();
  const room = useRoomStore((s) => s.room);
  const volume = useRoomStore((s) => s.volume);
  const setVolume = useRoomStore((s) => s.setVolume);
  const savedVolume = useRoomStore((s) => s.settings.volume_percent / 100);
  const showToast = useRoomStore((s) => s.showToast);
  const plainMode = useRoomStore((s) => s.settings.plain_mode);

  const fillRef = useRef<HTMLDivElement | null>(null);
  const elapsedRef = useRef<HTMLSpanElement | null>(null);
  const scrubberRef = useRef<HTMLInputElement | null>(null);
  const volumeRef = useRef<HTMLInputElement | null>(null);

  const playback = room?.playback;
  const track = playback?.current_track ?? null;
  const isPlaying = playback?.status === "playing";
  const isBuffering = playback?.status === "buffering";
  const durationMs = track?.duration_ms ?? 0;

  // Mise à jour fluide de la barre de progression sans re-render React par milliseconde.
  useEffect(() => {
    const syncDom = (posMs: number) => {
      const clamped = durationMs > 0 ? Math.min(posMs, durationMs) : 0;
      const pct = durationMs > 0 ? (clamped / durationMs) * 100 : 0;
      if (fillRef.current) {
        fillRef.current.style.width = `${pct}%`;
      }
      if (scrubberRef.current) {
        scrubberRef.current.value = String(Math.round(clamped));
      }
      if (elapsedRef.current) {
        elapsedRef.current.textContent = formatDuration(clamped);
      }
    };

    const { positionAnchorMs, positionSyncedAt } = useRoomStore.getState();
    syncDom(positionAnchorMs);

    if (!isPlaying || durationMs <= 0) {
      return;
    }

    // Mode sobre et thème rétro : une mise à jour à chaque seconde affichée, au lieu d'une par image.
    if (plainMode || retro) {
      let timer = 0;
      const tickSecond = () => {
        const posMs = positionAnchorMs + performance.now() - positionSyncedAt;
        syncDom(posMs);
        timer = window.setTimeout(tickSecond, 1000 - (posMs % 1000));
      };
      tickSecond();
      return () => window.clearTimeout(timer);
    }

    let rafId = 0;
    const tick = () => {
      const elapsed = performance.now() - positionSyncedAt;
      syncDom(positionAnchorMs + elapsed);
      rafId = window.requestAnimationFrame(tick);
    };
    rafId = window.requestAnimationFrame(tick);
    return () => window.cancelAnimationFrame(rafId);
  }, [
    isPlaying,
    durationMs,
    playback?.position_ms,
    track?.id,
    plainMode,
    retro,
  ]);

  const peerCount = room ? Object.keys(room.peers).length : 0;
  const skipRequired = peerCount > 0 ? Math.floor(peerCount / 2) + 1 : 1;
  const skipVotes = room?.skip_votes.length ?? 0;

  const badge = track ? formatQualityBadge(track.quality, track.source) : null;
  const lossless = track ? isTrackLossless(track.quality) : false;
  const safeCoverUrl = useTrackCover(track);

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

  const handleSeek = (nextMs: number) => {
    if (!track) return;
    void apiSeekTrack(nextMs);
  };

  return (
    <section className="stage relative flex flex-1 flex-col items-center justify-between overflow-hidden bg-ground px-8 py-7">
      {/* Ambiance dynamique subtile derrière le vinyle */}
      <div className="decor pointer-events-none absolute inset-0 overflow-hidden">
        {safeCoverUrl ? (
          <img
            src={safeCoverUrl}
            alt=""
            aria-hidden="true"
            referrerPolicy="no-referrer"
            className="absolute left-1/2 top-1/2 h-[30rem] w-[30rem] -translate-x-1/2 -translate-y-1/2 scale-125 rounded-full object-cover opacity-20 blur-[110px] saturate-150 transition-opacity duration-700"
          />
        ) : (
          <div className="absolute left-1/2 top-1/2 h-96 w-96 -translate-x-1/2 -translate-y-1/2 rounded-full bg-indigo-500/12 blur-[120px]" />
        )}
      </div>

      {/* Haut : statut / bouton ajout rapide */}
      <div className="stage-status relative z-10 flex w-full max-w-xl items-center justify-between">
        <span className="stage-status-label font-mono text-[11px] uppercase tracking-widest text-zinc-500">
          {isBuffering
            ? t("Synchronisation…")
            : isPlaying
              ? t("Lecture synchronisée")
              : track
                ? t("En pause")
                : t("Platine en attente")}
        </span>

        <button
          type="button"
          onClick={() => void handleOpenFiles()}
          className="flex cursor-pointer items-center gap-1.5 rounded-lg border border-white/[0.08] bg-panel/80 px-3 py-1.5 text-xs text-zinc-300 backdrop-blur-md transition hover:border-white/[0.16] hover:text-white"
        >
          <FolderPlus className="h-3.5 w-3.5 text-indigo-400" />
          <span>{t("Ajouter un fichier")}</span>
        </button>
      </div>

      {/* Centre : Disque Vinyle réaliste */}
      <div className="stage-center relative z-10 my-auto flex flex-col items-center">
        {retro ? (
          <AsciiVinyl
            playing={isPlaying}
            still={plainMode}
            coverUrl={safeCoverUrl}
          />
        ) : (
          <div className="stage-disc relative flex h-64 w-64 items-center justify-center sm:h-72 sm:w-72">
            {/* Ombre portée douce */}
            <div className="decor absolute inset-2 rounded-full bg-black/70 blur-2xl" />

            {/* Disque rotatif */}
            <div
              className="vinyl-disc relative flex h-full w-full items-center justify-center rounded-full border border-white/[0.08] shadow-2xl"
              style={{
                animationPlayState: isPlaying ? "running" : "paused",
              }}
            >
              {/* Sillons concentriques subtils */}
              <div className="vinyl-grooves absolute inset-1.5 rounded-full" />

              {/* Reflet lumineux spéculaire */}
              <div className="vinyl-sheen pointer-events-none absolute inset-0 rounded-full" />

              {/* Macaron central (pochette du morceau) */}
              <div className="stage-label relative z-10 flex h-24 w-24 items-center justify-center overflow-hidden rounded-full border-2 border-ground bg-raised shadow-inner sm:h-28 sm:w-28">
                {safeCoverUrl ? (
                  <img
                    src={safeCoverUrl}
                    alt={track?.title ?? ""}
                    referrerPolicy="no-referrer"
                    className="h-full w-full object-cover"
                  />
                ) : (
                  <Disc3 className="h-10 w-10 text-zinc-600" />
                )}
                {/* Axe central (spindle) */}
                <div className="absolute h-3.5 w-3.5 rounded-full border border-white/20 bg-ground shadow" />
              </div>
            </div>
          </div>
        )}

        {/* Métadonnées du morceau */}
        <div className="stage-meta mt-6 flex max-w-lg flex-col items-center text-center">
          <h2 className="line-clamp-1 text-xl font-semibold tracking-tight text-white">
            {track ? track.title : t("Aucun morceau en lecture")}
          </h2>
          <p className="mt-1 line-clamp-1 text-sm text-zinc-400">
            {track
              ? t("{artist} · ajouté par {name}", {
                  artist: tExact(track.artist),
                  name: track.added_by_name,
                })
              : t(
                  "Glissez un fichier FLAC/WAV/MP3 ou tapez !play <titre> dans le chat",
                )}
          </p>

          {badge && (
            <div className="stage-badge mt-3 flex items-center gap-2">
              <span
                className={`rounded-md border px-2.5 py-0.5 font-mono text-[11px] font-medium tracking-wider ${
                  lossless
                    ? "border-amber-400/35 bg-amber-400/10 text-amber-300"
                    : "border-white/[0.1] bg-white/[0.04] text-zinc-300"
                }`}
              >
                {badge}
              </span>
              {track && (
                <button
                  type="button"
                  onClick={() => void saveTrack(track)}
                  title={t("Enregistrer ce morceau sur cet ordinateur")}
                  className="flex cursor-pointer items-center gap-1.5 rounded-md border border-white/[0.1] bg-white/[0.04] px-2.5 py-0.5 text-[11px] text-zinc-300 transition hover:border-white/[0.2] hover:text-white"
                >
                  <Download decor className="h-3 w-3" />
                  <span>{t("Enregistrer")}</span>
                </button>
              )}
            </div>
          )}
        </div>
      </div>

      {/* Bas : Barre de progression + Contrôles transport & volume */}
      <div className="stage-bottom relative z-10 w-full max-w-xl space-y-4">
        {/* Barre de progression fluide (DOM refs, 0 re-render/ms) */}
        <div className="space-y-1.5">
          <div className="relative flex h-4 items-center">
            {retro ? (
              <div aria-hidden="true" className="ascii-bar">
                <div ref={fillRef} className="ascii-bar-done">
                  {BAR_DONE}
                </div>
                <div className="ascii-bar-left">{BAR_LEFT}</div>
              </div>
            ) : (
              <div className="h-1 w-full overflow-hidden rounded-full bg-white/[0.08]">
                <div
                  ref={fillRef}
                  className="h-full rounded-full bg-indigo-400 transition-[background-color]"
                  style={{ width: "0%" }}
                />
              </div>
            )}
            <input
              ref={scrubberRef}
              type="range"
              aria-label={t("Position de lecture")}
              min={0}
              max={Math.max(1, durationMs)}
              defaultValue={0}
              disabled={!track}
              onChange={(e) => handleSeek(Number(e.target.value))}
              className="absolute inset-0 h-full w-full cursor-pointer opacity-0 disabled:cursor-default"
            />
          </div>
          <div className="stage-times flex items-center justify-between font-mono text-[11px] text-zinc-500">
            <span ref={elapsedRef}>0:00</span>
            <span>{formatDuration(durationMs)}</span>
          </div>
        </div>

        {/* Boutons Play/Pause, Skip + votes, Volume local */}
        <div className="stage-controls flex items-center justify-between gap-4">
          {/* Volume local */}
          <div className="stage-volume flex w-36 items-center gap-2">
            <button
              type="button"
              onClick={() => handleVolumeChange(volume > 0 ? 0 : savedVolume)}
              className="cursor-pointer text-zinc-400 transition hover:text-white"
              aria-label={
                volume === 0 ? t("Réactiver le son") : t("Couper le son")
              }
            >
              {volume === 0 ? (
                <VolumeX className="h-4 w-4" />
              ) : (
                <Volume2 className="h-4 w-4" />
              )}
            </button>
            <input
              ref={volumeRef}
              type="range"
              aria-label={t("Volume local")}
              min={0}
              max={1}
              step={0.01}
              value={volume}
              onChange={(e) => handleVolumeChange(Number(e.target.value))}
              className="h-1 w-full cursor-pointer accent-indigo-400"
            />
          </div>

          {/* Transport central */}
          <div className="flex items-center gap-3">
            <button
              type="button"
              disabled={!track}
              onClick={() => void apiTogglePlayPause()}
              className="stage-play flex h-11 w-11 cursor-pointer items-center justify-center rounded-full bg-white text-ground shadow-lg transition hover:scale-105 disabled:cursor-not-allowed disabled:opacity-35"
              aria-label={isPlaying ? t("Mettre en pause") : t("Lire")}
            >
              {isPlaying ? (
                <Pause className="h-5 w-5 fill-current" />
              ) : (
                <Play className="ml-0.5 h-5 w-5 fill-current" />
              )}
            </button>

            <button
              type="button"
              disabled={!track}
              onClick={() => void apiRequestSkip()}
              className="flex cursor-pointer items-center gap-1.5 rounded-full border border-white/[0.1] bg-panel px-3.5 py-2 text-xs font-medium text-zinc-200 transition hover:border-white/[0.2] hover:text-white disabled:cursor-not-allowed disabled:opacity-35"
              title={t("Voter pour passer (!skip)")}
            >
              <SkipForward className="h-4 w-4" />
              <span className="stage-skip-label">Skip</span>
              {track && (
                <span className="rounded bg-white/[0.08] px-1.5 py-0.5 font-mono text-[10px] text-zinc-300">
                  {skipVotes}/{skipRequired}
                </span>
              )}
            </button>
          </div>

          {/* Équilibreur droite */}
          <div className="stage-side flex w-36 justify-end font-mono text-[11px] text-zinc-500">
            <span className="max-[960px]:hidden">
              {Math.round(volume * 100)}%
            </span>
            <PanelToggles />
          </div>
        </div>
      </div>
    </section>
  );
}
