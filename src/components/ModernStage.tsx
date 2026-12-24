import type { CSSProperties } from "react";
import {
  Disc3,
  Download,
  FolderPlus,
  Music2,
  Pause,
  Play,
  SkipForward,
  Volume2,
  VolumeX,
} from "./icons";
import { DownloadStatus } from "./DownloadStatus";
import { LiveStatus } from "./LiveStatus";
import { PanelToggles } from "./PanelToggles";
import { currentLanguage, t, tExact } from "../lib/i18n";
import { saveTrack } from "../lib/saveTrack";
import { apiRequestSkip, apiTogglePlayPause } from "../lib/tauri";
import { useShownNames } from "../lib/trackNames";
import { useStage } from "../lib/useStage";
import { useTrackCover } from "../lib/useTrackCover";
import {
  FORMAT_LABELS,
  formatDuration,
  formatLength,
  formatSourceLabel,
  isTrackLossless,
  type AudioQuality,
  type Track,
} from "../types/room";

/** Lignes du tableau « À suivre » ; `modern-stage.css` en retire quand la hauteur manque. */
const UPCOMING_ROWS = 4;

/** « FLAC, 44,1 kHz, sans perte » ; `null` tant que le format n'est pas connu. */
function describeQuality(quality: AudioQuality): string | null {
  if (quality.format === "unknown") return null;
  const parts = [FORMAT_LABELS[quality.format]];
  if (quality.sample_rate_hz) {
    const khz = quality.sample_rate_hz / 1000;
    parts.push(`${khz.toLocaleString(currentLanguage())} kHz`);
  }
  if (isTrackLossless(quality)) parts.push(t("sans perte"));
  else if (quality.bitrate_kbps) parts.push(`${quality.bitrate_kbps} kbit/s`);
  return parts.join(", ");
}

function UpcomingRow({ track }: { track: Track }) {
  const coverUrl = useTrackCover(track);
  const { title, artist, original } = useShownNames()(track);
  return (
    <tr title={original}>
      <td>
        {coverUrl ? (
          <img src={coverUrl} alt="" referrerPolicy="no-referrer" />
        ) : (
          <Music2 />
        )}
        {title}
      </td>
      <td>{artist}</td>
      <td>{track.added_by_name}</td>
      <td>{formatLength(track)}</td>
    </tr>
  );
}

function Upcoming({ queue }: { queue: Track[] }) {
  const duration = formatDuration(
    queue.reduce((total, track) => total + track.duration_ms, 0),
  );
  return (
    <div className="upcoming">
      <table>
        <thead>
          <tr>
            <th>{t("À suivre")}</th>
            <th>{t("Artiste")}</th>
            <th>{t("Ajouté par")}</th>
            <th>{t("Durée")}</th>
          </tr>
        </thead>
        <tbody>
          {queue.slice(0, UPCOMING_ROWS).map((track) => (
            <UpcomingRow key={track.id} track={track} />
          ))}
        </tbody>
      </table>
      <p>
        {queue.length === 0
          ? t("La queue est vide.")
          : queue.length === 1
            ? t("1 morceau, {duration}", { duration })
            : t("{count} morceaux, {duration}", {
                count: queue.length,
                duration,
              })}
      </p>
    </div>
  );
}

/** Platine du thème Moderne : barre d'outils, morceau en cours, suite, panneau de lecture. */
export function ModernStage() {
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
  const quality = track && describeQuality(track.quality);

  return (
    <section className="modern-stage">
      <div className="stage-tools">
        <button
          type="button"
          onClick={() => void handleOpenFiles()}
          title={t("Ajouter un fichier")}
          className="btn"
        >
          <FolderPlus />
          <span>{t("Ajouter un fichier")}</span>
        </button>
        {track && !live && (
          <button
            type="button"
            onClick={() => void saveTrack(track)}
            title={t("Enregistrer ce morceau sur cet ordinateur")}
            className="btn"
          >
            <Download />
            <span>{t("Enregistrer")}</span>
          </button>
        )}
        <div className="stage-state">
          <span>{live ? <LiveStatus live={live} /> : statusLabel}</span>
          {room && <DownloadStatus room={room} />}
        </div>
      </div>

      <div className="now-frame">
        <div className="now">
          <div
            className="vinyl-disc"
            style={{ animationPlayState: isPlaying ? "running" : "paused" }}
          >
            <div className="vinyl-grooves" />
            <div className="vinyl-sheen" />
            <div className="vinyl-label">
              {coverUrl ? (
                <img
                  src={coverUrl}
                  alt={track?.title ?? ""}
                  referrerPolicy="no-referrer"
                />
              ) : (
                <Disc3 />
              )}
            </div>
            <div className="vinyl-spindle" />
          </div>

          <div className="now-text">
            <h2 title={shown?.original}>{shown?.title ?? t("Aucun morceau en lecture")}</h2>
            <p>
              {track
                ? shown?.artist
                : t(
                    "Glissez un fichier FLAC/WAV/MP3 ou tapez !play <titre> dans le chat",
                  )}
            </p>
            {track && (
              <dl>
                <dt>{t("Ajouté par")}</dt>
                <dd>{track.added_by_name}</dd>
                {quality && (
                  <>
                    <dt>{t("Format")}</dt>
                    <dd>{quality}</dd>
                  </>
                )}
                <dt>{t("Source")}</dt>
                <dd>{tExact(formatSourceLabel(track))}</dd>
              </dl>
            )}
          </div>
        </div>
      </div>

      {room && <Upcoming queue={room.queue} />}

      <div className="player">
        <button
          type="button"
          disabled={!track || live !== null}
          onClick={() => void apiTogglePlayPause()}
          className="btn btn-primary player-play"
          aria-label={isPlaying ? t("Mettre en pause") : t("Lire")}
        >
          {isPlaying ? (
            <Pause className="fill-current" />
          ) : (
            <Play className="fill-current" />
          )}
        </button>
        <button
          type="button"
          disabled={!track}
          onClick={() => void (endLive ?? apiRequestSkip)()}
          title={endLive ? t("Terminer le live (!endlive)") : t("Voter pour passer (!skip)")}
          className="btn player-skip"
        >
          <SkipForward />
          <span>{endLive ? t("Terminer le live") : "Skip"}</span>
          {track && !endLive && (
            <span>
              {skipVotes}/{skipRequired}
            </span>
          )}
        </button>

        <div className="player-seek">
          <span ref={elapsedRef}>0:00</span>
          <input
            ref={scrubberRef}
            type="range"
            aria-label={t("Position de lecture")}
            min={0}
            max={Math.max(1, durationMs)}
            defaultValue={0}
            disabled={!track || live !== null}
            onChange={(e) => handleSeek(Number(e.target.value))}
            className="slider"
          />
          <span>{live ? "LIVE" : formatDuration(durationMs)}</span>
        </div>

        <div className="player-volume">
          <button
            type="button"
            onClick={toggleMute}
            className="btn"
            aria-label={
              volume === 0 ? t("Réactiver le son") : t("Couper le son")
            }
          >
            {volume === 0 ? <VolumeX /> : <Volume2 />}
          </button>
          <input
            ref={volumeRef}
            type="range"
            aria-label={t("Volume local")}
            title={`${Math.round(volume * 100)} %`}
            min={0}
            max={1}
            step={0.01}
            value={volume}
            onChange={(e) => handleVolumeChange(Number(e.target.value))}
            className="slider"
            style={{ "--pos": volume } as CSSProperties}
          />
        </div>
        <PanelToggles />
      </div>
    </section>
  );
}
