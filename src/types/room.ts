export type TrackSource =
  | "local_file"
  | "you_tube"
  | "sound_cloud"
  | "spotify_resolved";

export type AudioFormat =
  | "flac"
  | "wav"
  | "aiff"
  | "alac"
  | "mp3"
  | "ogg_vorbis"
  | "opus"
  | "aac"
  | "unknown";

export interface AudioQuality {
  format: AudioFormat;
  sample_rate_hz: number | null;
  bit_depth: number | null;
  bitrate_kbps: number | null;
  is_lossless: boolean;
}

export interface Track {
  id: string;
  title: string;
  artist: string;
  duration_ms: number;
  source: TrackSource;
  quality: AudioQuality;
  /** Nom exact pour last.fm, donné par le fichier ou YouTube Music. */
  song?: { artist: string; title: string; album?: string | null } | null;
  /** Lien d'origine ; absent si l'hôte a une ancienne version. */
  source_url?: string | null;
  cover_url: string | null;
  cover_hash?: string | null;
  cover_ext?: string | null;
  blob_hash: string | null;
  file_ext: string | null;
  /** Direct de `added_by`, sans fichier. */
  live?: { delay_secs: number } | null;
  added_by: string;
  added_by_name: string;
}

/** Artiste et titre nettoyés, pour l'affichage. */
export interface TrackName {
  title: string;
  artist: string;
}

/** Compte last.fm de l'utilisateur, tel que montré dans les réglages. */
export interface LastfmStatus {
  /** Faux si l'app a été compilée sans clé last.fm. */
  available: boolean;
  username: string | null;
  needs_reconnect: boolean;
  /** Page d'autorisation, pendant une connexion. */
  auth_url: string | null;
  waiting: number;
  /** Morceau en cours ; sans artiste s'il n'a pas été reconnu. */
  current: { track_id: string; title: string; artist: string | null } | null;
}

export interface PeerInfo {
  id: string;
  name: string;
  is_host: boolean;
}

export type PlaybackStatus = "idle" | "buffering" | "playing" | "paused";

export interface PlaybackState {
  status: PlaybackStatus;
  current_track: Track | null;
  position_ms: number;
  host_start_at_ms: number | null;
  ready_peers: string[];
  /** Membres qui reçoivent encore le morceau actif. */
  downloads: Record<string, DownloadProgress>;
  /** Temps restant avant le début d'un live. */
  starts_in_ms: number;
}

export interface DownloadProgress {
  received_bytes: number;
  /** 0 tant que la taille du fichier n'est pas connue. */
  total_bytes: number;
}

/** Ordre de passage des morceaux, choisi par l'hôte. */
export type QueueMode = "take_turns" | "free";

export type QueueEdit =
  | { kind: "remove"; track_id: string }
  | { kind: "move"; track_id: string; earlier: boolean };

export interface RoomState {
  room_name: string;
  host_id: string;
  local_peer_id: string;
  is_host: boolean;
  is_public: boolean;
  requires_password: boolean;
  peers: Record<string, PeerInfo>;
  queue: Track[];
  queue_mode: QueueMode;
  playback: PlaybackState;
  skip_vote_track_id: string | null;
  skip_votes: string[];
}

export type Language = "fr" | "en";
export type Theme = "modern" | "retro";
/** Voies gardées de l'entrée son. */
export type InputChannels = "stereo" | "left" | "right";

export interface UserSettings {
  privacy_relay_only: boolean;
  audio_normalization: boolean;
  online_cover_lookup: boolean;
  /** `null` tant que l'utilisateur n'a pas répondu à la question du premier lancement. */
  keep_tracks: boolean | null;
  save_folder: string | null;
  /** Dossiers épinglés dans la fenêtre de choix de dossier. */
  pinned_folders: string[];
  plain_mode: boolean;
  username: string | null;
  /** `null` : langue du système. */
  language: Language | null;
  theme: Theme;
  /** Dernier volume choisi, de 1 à 100 (le mode muet n'est pas retenu). */
  volume_percent: number;
  /** `null` : entrée du système. */
  input_device: string | null;
  input_channels: InputChannels;
  /** « M'entendre » : rejoue l'entrée ici pendant un live ou un test. */
  monitor_input: boolean;
  /** `null` : sortie du système. */
  output_device: string | null;
  ytdlp_notice_hidden: boolean;
}

export interface Folder {
  name: string;
  path: string;
}

export interface FolderListing {
  path: string;
  parent: string | null;
  folders: Folder[];
  /** Vrai si le dossier en contient plus que la liste. */
  truncated: boolean;
}

/** Raccourci de la fenêtre de choix de dossier. `name` ne sert qu'aux disques. */
export interface Place {
  kind: "home" | "music" | "downloads" | "documents" | "desktop" | "drive";
  name: string;
  path: string;
}

/** Choix de dossier en attente : `resolve` reçoit le chemin, ou `null` si annulé. */
export interface FolderRequest {
  start: string | null;
  resolve: (folder: string | null) => void;
}

export interface SavedChannel {
  id: string;
  name: string;
  ticket: string;
  is_host: boolean;
  is_public: boolean;
  /** Le mot de passe doit être saisi avant de rouvrir ou de rejoindre le salon. */
  needs_password: boolean;
}

export interface FavoriteTrack {
  id: string;
  title: string;
  artist: string;
  duration_ms: number;
  source_url: string | null;
  quality_badge: string;
  added_by_name: string;
  saved_at: number;
}

export interface PublicRoomAnnouncement {
  room_id: string;
  name: string;
  current_track_title: string | null;
  peer_count: number;
  ticket: string;
  host_id: string;
}

export interface SessionHistoryItem {
  id: string;
  title: string;
  artist: string;
  duration_ms: number;
  quality_badge: string;
  added_by_name: string;
  cover_url: string | null;
  played_at: number;
  /** Morceau complet, pour pouvoir le remettre dans la file. */
  track: Track;
}

export type P2pStatus =
  | "disconnected"
  | "connecting"
  | "connected_direct"
  | "connected_relay";

export interface AudioDeviceInfo {
  id: string;
  name: string;
  is_default: boolean;
}

export interface YtDlpStatus {
  available: boolean;
  version: string | null;
}

export type ChatEntryKind =
  | "user"
  | "command"
  | "system"
  | "track_added"
  | "vote_skip"
  | "help_local"
  | "queue_local"
  | "np_local";

export interface ChatEntry {
  id: string;
  kind: ChatEntryKind;
  sender_name: string;
  content: string;
  meta: string | null;
}

export interface RoomSessionSnapshot {
  state: RoomState;
  ticket: string | null;
  p2p_status: P2pStatus;
}

const LOSSLESS_FORMATS = new Set<AudioFormat>(["flac", "wav", "aiff", "alac"]);

export const FORMAT_LABELS: Record<AudioFormat, string> = {
  flac: "FLAC",
  wav: "WAV",
  aiff: "AIFF",
  alac: "ALAC",
  mp3: "MP3",
  ogg_vorbis: "OGG",
  opus: "OPUS",
  aac: "AAC",
  unknown: "AUDIO",
};

export function isTrackLossless(quality: AudioQuality): boolean {
  return quality.is_lossless && LOSSLESS_FORMATS.has(quality.format);
}

export function formatBadge({ quality, source, live }: Track): string {
  if (live) return "LIVE";
  if (isTrackLossless(quality)) {
    let label = `LOSSLESS ${FORMAT_LABELS[quality.format]}`;
    if (quality.sample_rate_hz) {
      const sr = quality.sample_rate_hz;
      label += sr % 1000 === 0 ? ` ${sr / 1000}kHz` : ` ${(sr / 1000).toFixed(1)}kHz`;
    }
    return label;
  }

  switch (source) {
    case "you_tube":
      return "YOUTUBE";
    case "sound_cloud":
      return "SOUNDCLOUD";
    case "spotify_resolved":
      return "SPOTIFY → YT";
    case "local_file": {
      let label = FORMAT_LABELS[quality.format];
      if (quality.bitrate_kbps) {
        label += ` ${quality.bitrate_kbps}k`;
      }
      return label;
    }
  }
}

export function formatSourceLabel({ source, live }: Track): string {
  if (live) return "Live";
  switch (source) {
    case "local_file":
      return "Fichier local";
    case "you_tube":
      return "YouTube";
    case "sound_cloud":
      return "SoundCloud";
    case "spotify_resolved":
      return "Spotify (résolu via yt-dlp)";
  }
}

/** Un live n'a pas de durée. */
export function formatLength(track: Track): string {
  return track.live ? "LIVE" : formatDuration(track.duration_ms);
}

export function formatDuration(ms: number): string {
  if (!Number.isFinite(ms) || ms < 0) return "0:00";
  const totalSec = Math.floor(ms / 1000);
  const mins = Math.floor(totalSec / 60);
  const secs = totalSec % 60;
  return `${mins}:${secs.toString().padStart(2, "0")}`;
}
