import { AsciiVinyl } from "./AsciiVinyl";
import {
  Download,
  FolderPlus,
  Pause,
  Play,
  SkipForward,
  Volume2,
  VolumeX,
} from "./icons";
import { DownloadStatus } from "./DownloadStatus";
import { LiveStatus } from "./LiveStatus";
import { PanelToggles } from "./PanelToggles";
import { t } from "../lib/i18n";
import { saveTrack } from "../lib/saveTrack";
import { apiRequestSkip, apiTogglePlayPause } from "../lib/tauri";
import { useShownNames } from "../lib/trackNames";
import { useStage } from "../lib/useStage";
import { useRoomStore } from "../store/useRoomStore";
import {
  formatBadge,
  formatDuration,
  isTrackLossless,
} from "../types/room";

/** Traits de la barre de lecture : assez pour la remplir, l'excédent est masqué. */
const BAR_DONE = "=".repeat(120);
const BAR_LEFT = "-".repeat(120);

/** Platine du thème rétro. */
export function RetroStage() {
  const {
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
  } = useStage();
  const shownName = useShownNames();
  const shown = track && shownName(track);
  const plainMode = useRoomStore((s) => s.settings.plain_mode);
  const badge = track ? formatBadge(track) : null;
  const lossless = track ? isTrackLossless(track.quality) : false;

  return (
    <section className="stage relative flex flex-1 flex-col items-center justify-between overflow-hidden bg-ground px-8 py-7">
      {/* Haut : statut / bouton ajout rapide */}
      <div className="stage-status relative z-10 flex w-full max-w-xl items-center justify-between">
        <span
          className={`stage-status-label ${live ? "is-live" : ""} text-xs text-zinc-400 retro:text-small retro:uppercase retro:text-zinc-500`}
        >
          {live ? <LiveStatus live={live} /> : statusLabel}
          {room && <DownloadStatus room={room} />}
        </span>

        <button
          type="button"
          onClick={() => void handleOpenFiles()}
          className="btn flex cursor-pointer items-center gap-1.5 rounded-lg border border-white/[0.08] bg-panel/80 px-3 py-1.5 text-xs text-zinc-300 transition hover:border-white/[0.16] hover:text-white"
        >
          <FolderPlus className="h-3.5 w-3.5 text-zinc-400 retro:text-white" />
          <span>{t("Ajouter un fichier")}</span>
        </button>
      </div>

      {/* Centre : vinyle dessiné en caractères */}
      <div className="stage-center relative z-10 my-auto flex flex-col items-center">
        <AsciiVinyl
          playing={isPlaying}
          still={plainMode}
          coverUrl={coverUrl}
        />

        {/* Métadonnées du morceau */}
        <div className="stage-meta mt-6 flex max-w-lg flex-col items-center text-center">
          <h2 title={shown?.original} className="line-clamp-1 text-xl font-semibold tracking-tight text-white">
            {shown?.title ?? t("Aucun morceau en lecture")}
          </h2>
          <p className="mt-1 line-clamp-1 text-sm text-zinc-400">
            {track && shown
              ? t("{artist} · ajouté par {name}", {
                  artist: shown.artist,
                  name: track.added_by_name,
                })
              : t(
                  "Glissez un fichier FLAC/WAV/MP3 ou tapez !play <titre> dans le chat",
                )}
          </p>

          {badge && (
            <div className="stage-badge mt-3 flex items-center gap-2">
              <span
                className={`label rounded-md border px-2.5 py-0.5 text-small font-medium ${
                  lossless
                    ? "border-amber-400/35 bg-amber-400/10 text-amber-300"
                    : "border-white/[0.1] bg-white/[0.04] text-zinc-300"
                }`}
              >
                {badge}
              </span>
              {track && !live && (
                <button
                  type="button"
                  onClick={() => void saveTrack(track)}
                  title={t("Enregistrer ce morceau sur cet ordinateur")}
                  className="btn flex cursor-pointer items-center gap-1.5 rounded-md border border-white/[0.1] bg-white/[0.04] px-2.5 py-0.5 text-small text-zinc-300 transition hover:border-white/[0.2] hover:text-white"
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
        {/* Barre de progression (DOM refs, sans re-render) */}
        <div className="space-y-1.5">
          <div className="relative flex h-4 items-center">
            <div aria-hidden="true" className="ascii-bar">
              <div ref={fillRef} className="ascii-bar-done">
                {BAR_DONE}
              </div>
              <div className="ascii-bar-left">{BAR_LEFT}</div>
            </div>
            <input
              ref={scrubberRef}
              type="range"
              aria-label={t("Position de lecture")}
              min={0}
              max={Math.max(1, durationMs)}
              defaultValue={0}
              disabled={!track || live !== null}
              onChange={(e) => handleSeek(Number(e.target.value))}
              className="absolute inset-0 h-full w-full cursor-pointer opacity-0 disabled:cursor-default"
            />
          </div>
          <div className="stage-times flex items-center justify-between text-small text-zinc-500">
            <span ref={elapsedRef}>0:00</span>
            <span>{live ? "LIVE" : formatDuration(durationMs)}</span>
          </div>
        </div>

        {/* Boutons Play/Pause, Skip + votes, Volume local */}
        <div className="stage-controls flex items-center justify-between gap-4">
          {/* Volume local */}
          <div className="stage-volume flex w-36 items-center gap-2">
            <button
              type="button"
              onClick={toggleMute}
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
              disabled={!track || live !== null}
              onClick={() => void apiTogglePlayPause()}
              className="btn btn-primary stage-play flex h-11 w-11 cursor-pointer items-center justify-center rounded-full bg-white text-ground disabled:cursor-not-allowed disabled:opacity-35"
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
              onClick={() => void (endLive ?? apiRequestSkip)()}
              className="btn stage-skip flex cursor-pointer items-center gap-1.5 rounded-full border border-white/[0.1] bg-panel px-3.5 py-2 text-xs font-medium text-zinc-200 transition hover:border-white/[0.2] hover:text-white disabled:cursor-not-allowed disabled:opacity-35"
              title={
                endLive
                  ? t("Terminer le live (!endlive)")
                  : t("Voter pour passer (!skip)")
              }
            >
              <SkipForward className="h-4 w-4" />
              <span className="stage-skip-label">
                {endLive ? t("Terminer le live") : "Skip"}
              </span>
              {track && !endLive && (
                <span className="counter rounded bg-white/[0.08] px-1.5 py-0.5 text-tiny text-zinc-300">
                  {skipVotes}/{skipRequired}
                </span>
              )}
            </button>
          </div>

          {/* Équilibreur droite */}
          <div className="stage-side flex w-36 justify-end text-small text-zinc-500">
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
