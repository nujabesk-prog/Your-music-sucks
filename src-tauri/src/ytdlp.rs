//! Media Resolver — Wrapper asynchrone `yt-dlp` et résolution oEmbed Spotify.
//!
//! Stratégie de distribution unifiée : l'hôte télécharge le flux audio brut sur disque
//! via `yt-dlp` afin de le lire via `symphonia` et le partager bit-exact via `iroh-blobs`.

use std::path::{Path, PathBuf};

use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use url::{Host, Url};

use crate::media_tools::MediaTools;
use crate::p2p::{sanitize_audio_ext, validate_safe_cache_child};
use crate::p2p_guards::sanitize_cover_url;
use crate::room::{AudioFormat, AudioQuality, TrackSource};
use crate::song_names::Song;

/// Message court et sans détail interne renvoyé en cas d'entrée rejetée.
pub const INVALID_QUERY_ERROR: &str = "Lien ou recherche non pris en charge.";
/// Message court renvoyé si le format audio téléchargé n'est pas pris en charge.
pub const UNSUPPORTED_AUDIO_FORMAT_ERROR: &str = "Format audio non pris en charge.";
/// Message court renvoyé si le fichier téléchargé est invalide ou hors du cache.
pub const INVALID_DOWNLOAD_PATH_ERROR: &str = "Fichier audio téléchargé invalide.";

/// Sélecteur de format `yt-dlp` strictement orienté audio, aligné sur `ALLOWED_AUDIO_EXTENSIONS`
/// (sans fallback `/best` susceptible de télécharger un flux vidéo ou un conteneur non audio).
pub const YTDLP_AUDIO_FORMAT_SELECTOR: &str =
    "bestaudio[ext=m4a]/bestaudio[ext=opus]/bestaudio[ext=webm]/bestaudio[ext=ogg]/bestaudio[ext=mp3]/bestaudio[ext=aac]/bestaudio[ext=flac]/bestaudio[ext=wav]";

const MAX_QUERY_LEN: usize = 512;
const MAX_SEARCH_LEN: usize = 200;

const YOUTUBE_HOSTS: &[&str] = &[
    "youtube.com",
    "www.youtube.com",
    "m.youtube.com",
    "music.youtube.com",
    "youtu.be",
];
const SOUNDCLOUD_HOSTS: &[&str] = &[
    "soundcloud.com",
    "www.soundcloud.com",
    "m.soundcloud.com",
    "on.soundcloud.com",
];
const SPOTIFY_HOSTS: &[&str] = &["open.spotify.com"];

/// Statut de `yt-dlp`, celui de l'application ou celui de l'ordinateur.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct YtDlpStatus {
    pub available: bool,
    pub version: Option<String>,
}

/// Résultat d'une résolution + téléchargement audio par l'hôte.
#[derive(Debug, Clone)]
pub struct ResolvedMedia {
    pub file_path: PathBuf,
    pub title: String,
    pub artist: String,
    pub duration_ms: u64,
    pub source: TrackSource,
    pub quality: AudioQuality,
    pub song: Option<Song>,
    pub source_url: Option<String>,
    pub cover_url: Option<String>,
    pub file_ext: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SpotifyOEmbed {
    title: String,
    #[serde(default)]
    author_name: Option<String>,
    #[serde(default)]
    thumbnail_url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct YtDlpMetadata {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    artist: Option<String>,
    #[serde(default)]
    artists: Option<Vec<String>>,
    #[serde(default)]
    track: Option<String>,
    #[serde(default)]
    album: Option<String>,
    #[serde(default)]
    uploader: Option<String>,
    #[serde(default)]
    channel: Option<String>,
    #[serde(default)]
    duration: Option<f64>,
    #[serde(default)]
    webpage_url: Option<String>,
    #[serde(default)]
    thumbnail: Option<String>,
    #[serde(default)]
    ext: Option<String>,
    #[serde(default)]
    acodec: Option<String>,
    #[serde(default)]
    abr: Option<f64>,
    #[serde(default)]
    asr: Option<u32>,
    #[serde(default)]
    filename: Option<String>,
    #[serde(default, rename = "_filename")]
    underscore_filename: Option<String>,
}

impl YtDlpMetadata {
    /// Nom du morceau donné par YouTube Music, quand la vidéo y est rattachée.
    fn song(&self) -> Option<Song> {
        let first = self.artists.as_ref().and_then(|artists| artists.first());
        let artist = first.or(self.artist.as_ref())?.trim();
        let title = self.track.as_ref()?.trim();
        (!artist.is_empty() && !title.is_empty()).then(|| Song {
            artist: artist.to_string(),
            title: title.to_string(),
            album: self.album.clone().filter(|album| !album.trim().is_empty()),
        })
    }
}

/// Classification d'une requête utilisateur (`!play <query>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClassifiedQuery {
    SpotifyUrl(String),
    YouTubeUrl(String),
    SoundCloudUrl(String),
    Search(String),
}

pub fn classify_query(raw: &str) -> std::result::Result<ClassifiedQuery, &'static str> {
    if raw.contains('\0') {
        return Err(INVALID_QUERY_ERROR);
    }

    let q = raw.trim();
    if q.is_empty()
        || q.chars().count() > MAX_QUERY_LEN
        || q.chars().any(|c| c.is_control())
        || q.starts_with('-')
    {
        return Err(INVALID_QUERY_ERROR);
    }

    let lower = q.to_ascii_lowercase();
    let looks_like_url = lower.contains("://")
        || lower.starts_with("http:")
        || lower.starts_with("https:")
        || lower.starts_with("www.")
        || lower.starts_with("file:");

    if looks_like_url {
        let parsed = Url::parse(q).map_err(|_| INVALID_QUERY_ERROR)?;
        if parsed.scheme() != "https" {
            return Err(INVALID_QUERY_ERROR);
        }
        if !parsed.username().is_empty() || parsed.password().is_some() {
            return Err(INVALID_QUERY_ERROR);
        }
        let host = match parsed.host() {
            Some(Host::Domain(domain)) => domain.to_ascii_lowercase(),
            _ => return Err(INVALID_QUERY_ERROR),
        };
        if SPOTIFY_HOSTS.contains(&host.as_str()) {
            return Ok(ClassifiedQuery::SpotifyUrl(parsed.to_string()));
        }
        if YOUTUBE_HOSTS.contains(&host.as_str()) {
            return Ok(ClassifiedQuery::YouTubeUrl(parsed.to_string()));
        }
        if SOUNDCLOUD_HOSTS.contains(&host.as_str()) {
            return Ok(ClassifiedQuery::SoundCloudUrl(parsed.to_string()));
        }
        return Err(INVALID_QUERY_ERROR);
    }

    if q.chars().count() > MAX_SEARCH_LEN {
        return Err(INVALID_QUERY_ERROR);
    }

    Ok(ClassifiedQuery::Search(q.to_string()))
}

/// Vrai pour un lien direct accepté par `!play` (une recherche n'en est pas un).
pub fn is_media_url(raw: &str) -> bool {
    matches!(classify_query(raw), Ok(kind) if !matches!(kind, ClassifiedQuery::Search(_)))
}

fn detect_format_from_ytdlp(ext: Option<&str>, acodec: Option<&str>) -> AudioFormat {
    let codec = acodec.unwrap_or_default().to_ascii_lowercase();
    let ext_l = ext.unwrap_or_default().to_ascii_lowercase();
    if codec.contains("opus") || ext_l == "opus" {
        AudioFormat::Opus
    } else if codec.contains("vorbis") || ext_l == "ogg" {
        AudioFormat::OggVorbis
    } else if codec.contains("mp4a") || codec.contains("aac") || ext_l == "m4a" || ext_l == "aac" {
        AudioFormat::Aac
    } else if codec.contains("mp3") || ext_l == "mp3" {
        AudioFormat::Mp3
    } else if codec.contains("flac") || ext_l == "flac" {
        AudioFormat::Flac
    } else {
        AudioFormat::Unknown
    }
}

/// Gestionnaire de résolution média (`yt-dlp` + Spotify oEmbed).
#[derive(Debug, Clone)]
pub struct MediaResolver {
    cache_dir: PathBuf,
    tools: MediaTools,
    http: reqwest::Client,
}

impl MediaResolver {
    pub fn new(cache_dir: PathBuf, tools: MediaTools) -> Self {
        Self {
            cache_dir,
            tools,
            http: reqwest::Client::new(),
        }
    }

    pub fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    pub fn tools(&self) -> &MediaTools {
        &self.tools
    }

    /// Vérifie que `yt-dlp` est présent et démarre.
    pub async fn check_availability(&self) -> YtDlpStatus {
        let output = self.tools.ytdlp_command().arg("--version").output().await;
        match output {
            Ok(out) if out.status.success() => {
                let version = String::from_utf8_lossy(&out.stdout).trim().to_string();
                YtDlpStatus {
                    available: true,
                    version: if version.is_empty() {
                        None
                    } else {
                        Some(version)
                    },
                }
            }
            _ => YtDlpStatus {
                available: false,
                version: None,
            },
        }
    }

    /// Extrait titre et artiste d'un lien Spotify via l'endpoint public oEmbed.
    async fn resolve_spotify_oembed(&self, spotify_url: &str) -> Result<SpotifyOEmbed> {
        let resp = self
            .http
            .get("https://open.spotify.com/oembed")
            .query(&[("url", spotify_url)])
            .send()
            .await
            .map_err(|e| {
                tracing::warn!("Requête Spotify oEmbed échouée: {e}");
                anyhow!("Impossible de récupérer les informations du titre.")
            })?;

        if !resp.status().is_success() {
            tracing::warn!("Spotify oEmbed a répondu avec le statut {}", resp.status());
            return Err(anyhow!("Impossible de récupérer les informations du titre."));
        }

        resp.json::<SpotifyOEmbed>().await.map_err(|e| {
            tracing::warn!("Décodage JSON Spotify oEmbed échoué: {e}");
            anyhow!("Impossible de récupérer les informations du titre.")
        })
    }

    async fn run_ytdlp(&self, args: &[&str]) -> Result<std::process::Output> {
        self.tools
            .ytdlp_command()
            .args(args)
            .output()
            .await
            .map_err(|e| {
                tracing::error!("Impossible d'exécuter yt-dlp: {e}");
                anyhow!("L'outil de téléchargement audio est indisponible.")
            })
    }

    /// Résout et télécharge le flux audio brut via `yt-dlp` dans le dossier cache.
    pub async fn resolve_and_download(&self, raw_query: &str) -> Result<ResolvedMedia> {
        tokio::fs::create_dir_all(&self.cache_dir)
            .await
            .map_err(|e| {
                tracing::error!(
                    "Création dossier cache {} échouée: {e}",
                    self.cache_dir.display()
                );
                anyhow!("Impossible d'ouvrir le stockage local.")
            })?;

        let classified = classify_query(raw_query).map_err(|msg| anyhow!("{msg}"))?;
        let given_url = match &classified {
            ClassifiedQuery::Search(_) => None,
            ClassifiedQuery::SpotifyUrl(url)
            | ClassifiedQuery::YouTubeUrl(url)
            | ClassifiedQuery::SoundCloudUrl(url) => Some(url.clone()),
        };
        let (ytdlp_target, source, spotify_meta) = match classified {
            ClassifiedQuery::SpotifyUrl(url) => {
                let oembed = self.resolve_spotify_oembed(&url).await?;
                let clean_title: String = oembed
                    .title
                    .chars()
                    .filter(|c| !c.is_control())
                    .collect();
                let search = match &oembed.author_name {
                    Some(author) if !author.trim().is_empty() => {
                        let clean_author: String =
                            author.chars().filter(|c| !c.is_control()).collect();
                        format!("ytsearch1:{clean_title} {clean_author}")
                    }
                    _ => format!("ytsearch1:{clean_title}"),
                };
                (search, TrackSource::SpotifyResolved, Some(oembed))
            }
            ClassifiedQuery::YouTubeUrl(url) => (url, TrackSource::YouTube, None),
            ClassifiedQuery::SoundCloudUrl(url) => (url, TrackSource::SoundCloud, None),
            ClassifiedQuery::Search(q) => (format!("ytsearch1:{q}"), TrackSource::YouTube, None),
        };

        let output_template = self
            .cache_dir
            .join("%(id)s.%(ext)s")
            .to_string_lossy()
            .to_string();

        // Sélection strictement audio alignée sur ALLOWED_AUDIO_EXTENSIONS (sans fallback /best)
        let args = [
            "-f",
            YTDLP_AUDIO_FORMAT_SELECTOR,
            "--no-playlist",
            "--no-warnings",
            "--print-json",
            "-o",
            &output_template,
            "--",
            &ytdlp_target,
        ];
        self.tools.ensure().await.map_err(|e| {
            tracing::error!("Installation de yt-dlp échouée : {e:#}");
            anyhow!("L'outil de téléchargement audio est indisponible.")
        })?;
        let mut out = self.run_ytdlp(&args).await?;
        // YouTube a pu changer : un seul nouvel essai, si une version plus récente existe.
        if !out.status.success() && self.tools.update().await.unwrap_or(false) {
            out = self.run_ytdlp(&args).await?;
        }

        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            tracing::warn!("yt-dlp a échoué : {stderr}");
            return Err(anyhow!("Impossible de télécharger ce titre."));
        }

        let stdout = String::from_utf8_lossy(&out.stdout);
        let json_line = stdout
            .lines()
            .rev()
            .find(|l| l.trim_start().starts_with('{'))
            .ok_or_else(|| {
                tracing::warn!("Aucune métadonnée JSON renvoyée par yt-dlp");
                anyhow!("Impossible de lire les informations de ce titre.")
            })?;

        let meta: YtDlpMetadata = serde_json::from_str(json_line).map_err(|e| {
            tracing::warn!("Parsing JSON yt-dlp échoué: {e}");
            anyhow!("Impossible de lire les informations de ce titre.")
        })?;

        let song = meta.song();
        let candidate_path = match meta.filename.or(meta.underscore_filename) {
            Some(path) => PathBuf::from(path),
            None => build_fallback_cache_path(
                &self.cache_dir,
                meta.id.as_deref(),
                meta.ext.as_deref(),
            )?,
        };

        let (file_path, normalized_ext) =
            resolve_and_confine_downloaded_file(&self.cache_dir, &candidate_path)?;

        // La page trouvée par yt-dlp, sauf pour Spotify dont le lien donne le vrai titre.
        let source_url = match source {
            TrackSource::SpotifyResolved => given_url,
            _ => meta.webpage_url.filter(|url| is_media_url(url)).or(given_url),
        };

        let format = detect_format_from_ytdlp(Some(normalized_ext), meta.acodec.as_deref());
        let bitrate_kbps = meta.abr.map(|b| b.round().max(0.0) as u32);
        let quality = AudioQuality::new(format, meta.asr, None, bitrate_kbps);
        let duration_ms = meta
            .duration
            .map(|d| (d.max(0.0) * 1000.0).round() as u64)
            .unwrap_or(0);

        let title = spotify_meta
            .as_ref()
            .map(|s| s.title.clone())
            .or(meta.title)
            .unwrap_or_else(|| raw_query.trim().to_string());

        let artist = spotify_meta
            .as_ref()
            .and_then(|s| s.author_name.clone())
            .or(meta.artist)
            .or(meta.uploader)
            .or(meta.channel)
            .unwrap_or_else(|| "Source Web".to_string());

        let cover_url = spotify_meta
            .and_then(|s| s.thumbnail_url)
            .and_then(|u| sanitize_cover_url(&u))
            .or_else(|| meta.thumbnail.as_deref().and_then(sanitize_cover_url));

        Ok(ResolvedMedia {
            file_path,
            title,
            artist,
            duration_ms,
            source,
            quality,
            song,
            source_url,
            cover_url,
            file_ext: Some(normalized_ext.to_string()),
        })
    }
}

/// Construit le chemin de repli `{id}.{ext}` uniquement après validation stricte de `ext`
/// et confinement du nom de fichier dans `cache_dir`.
fn build_fallback_cache_path(
    cache_dir: &Path,
    id: Option<&str>,
    ext: Option<&str>,
) -> Result<PathBuf> {
    let raw_id = id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow!(INVALID_DOWNLOAD_PATH_ERROR))?;
    let raw_ext = ext
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow!(UNSUPPORTED_AUDIO_FORMAT_ERROR))?;

    let normalized_ext = match sanitize_audio_ext(raw_ext) {
        Ok(valid) => valid,
        Err(_) => {
            // Si un fichier au format non pris en charge vient d'être créé dans cache_dir,
            // on le supprime proprement uniquement s'il est confiné dans cache_dir.
            if let Ok(unsafe_candidate) =
                validate_safe_cache_child(cache_dir, &format!("{raw_id}.{raw_ext}"))
            {
                if let (Ok(canon_dir), Ok(canon_file)) = (
                    std::fs::canonicalize(cache_dir),
                    std::fs::canonicalize(&unsafe_candidate),
                ) {
                    if canon_file.starts_with(&canon_dir)
                        && canon_file != canon_dir
                        && canon_file.is_file()
                    {
                        let _ = std::fs::remove_file(&canon_file);
                    }
                }
            }
            return Err(anyhow!(UNSUPPORTED_AUDIO_FORMAT_ERROR));
        }
    };

    let file_name = format!("{raw_id}.{normalized_ext}");
    validate_safe_cache_child(cache_dir, &file_name)
        .map_err(|_| anyhow!(INVALID_DOWNLOAD_PATH_ERROR))
}

/// Canonicalise `cache_dir` et le chemin téléchargé, vérifie qu'il s'agit d'un fichier régulier
/// strictement enfant de `cache_dir` et contrôle son extension réelle contre `ALLOWED_AUDIO_EXTENSIONS`.
fn resolve_and_confine_downloaded_file(
    cache_dir: &Path,
    candidate: &Path,
) -> Result<(PathBuf, &'static str)> {
    let resolved_candidate = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        cache_dir.join(candidate)
    };

    let canonical_cache_dir =
        std::fs::canonicalize(cache_dir).map_err(|_| anyhow!(INVALID_DOWNLOAD_PATH_ERROR))?;
    let canonical_file = std::fs::canonicalize(&resolved_candidate)
        .map_err(|_| anyhow!(INVALID_DOWNLOAD_PATH_ERROR))?;

    if !canonical_file.starts_with(&canonical_cache_dir) || canonical_file == canonical_cache_dir {
        return Err(anyhow!(INVALID_DOWNLOAD_PATH_ERROR));
    }

    if !canonical_file.is_file() {
        return Err(anyhow!(INVALID_DOWNLOAD_PATH_ERROR));
    }

    let raw_ext = match canonical_file.extension().and_then(|e| e.to_str()) {
        Some(ext) => ext,
        None => {
            let _ = std::fs::remove_file(&canonical_file);
            return Err(anyhow!(UNSUPPORTED_AUDIO_FORMAT_ERROR));
        }
    };

    let normalized_ext = match sanitize_audio_ext(raw_ext) {
        Ok(ext) => ext,
        Err(_) => {
            let _ = std::fs::remove_file(&canonical_file);
            return Err(anyhow!(UNSUPPORTED_AUDIO_FORMAT_ERROR));
        }
    };

    Ok((canonical_file, normalized_ext))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_query_handles_spotify_youtube_soundcloud_and_search() {
        assert_eq!(
            classify_query("https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT"),
            Ok(ClassifiedQuery::SpotifyUrl(
                "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT".to_string()
            ))
        );
        assert_eq!(
            classify_query("https://youtu.be/dQw4w9WgXcQ"),
            Ok(ClassifiedQuery::YouTubeUrl(
                "https://youtu.be/dQw4w9WgXcQ".to_string()
            ))
        );
        assert_eq!(
            classify_query("https://www.youtube.com/watch?v=dQw4w9WgXcQ"),
            Ok(ClassifiedQuery::YouTubeUrl(
                "https://www.youtube.com/watch?v=dQw4w9WgXcQ".to_string()
            ))
        );
        assert_eq!(
            classify_query("https://music.youtube.com/watch?v=dQw4w9WgXcQ"),
            Ok(ClassifiedQuery::YouTubeUrl(
                "https://music.youtube.com/watch?v=dQw4w9WgXcQ".to_string()
            ))
        );
        assert_eq!(
            classify_query("https://soundcloud.com/artist/track"),
            Ok(ClassifiedQuery::SoundCloudUrl(
                "https://soundcloud.com/artist/track".to_string()
            ))
        );
        assert_eq!(
            classify_query("https://on.soundcloud.com/abc123"),
            Ok(ClassifiedQuery::SoundCloudUrl(
                "https://on.soundcloud.com/abc123".to_string()
            ))
        );
        assert_eq!(
            classify_query("Daft Punk Veridis Quo"),
            Ok(ClassifiedQuery::Search("Daft Punk Veridis Quo".to_string()))
        );
    }

    #[test]
    fn classify_query_rejects_flag_injection_and_malicious_urls() {
        assert_eq!(
            classify_query("--exec=id https://youtube.com/watch?v=123"),
            Err(INVALID_QUERY_ERROR)
        );
        assert_eq!(
            classify_query("--exec=sh -c whoami youtube.com/watch?v=1"),
            Err(INVALID_QUERY_ERROR)
        );
        assert_eq!(
            classify_query("https://evil.com/?q=youtube.com/"),
            Err(INVALID_QUERY_ERROR)
        );
        assert_eq!(
            classify_query("https://evil.com/youtube.com/watch?v=1"),
            Err(INVALID_QUERY_ERROR)
        );
        assert_eq!(
            classify_query("https://youtube.com.evil.com/watch?v=1"),
            Err(INVALID_QUERY_ERROR)
        );
        assert_eq!(
            classify_query("file:///etc/passwd"),
            Err(INVALID_QUERY_ERROR)
        );
        assert_eq!(
            classify_query("http://127.0.0.1/test"),
            Err(INVALID_QUERY_ERROR)
        );
        assert_eq!(
            classify_query("https://127.0.0.1/test"),
            Err(INVALID_QUERY_ERROR)
        );
        assert_eq!(
            classify_query("http://youtube.com/watch?v=dQw4w9WgXcQ"),
            Err(INVALID_QUERY_ERROR)
        );
        assert_eq!(
            classify_query("www.youtube.com/watch?v=dQw4w9WgXcQ"),
            Err(INVALID_QUERY_ERROR)
        );
    }

    #[test]
    fn only_supported_links_can_be_kept_to_replay_a_track() {
        assert!(is_media_url("https://www.youtube.com/watch?v=dQw4w9WgXcQ"));
        assert!(is_media_url("https://soundcloud.com/artist/track"));
        assert!(!is_media_url("Daft Punk Veridis Quo"));
        assert!(!is_media_url("https://evil.com/watch?v=dQw4w9WgXcQ"));
    }

    #[test]
    fn classify_query_rejects_invalid_search_inputs() {
        assert_eq!(classify_query(""), Err(INVALID_QUERY_ERROR));
        assert_eq!(classify_query("   "), Err(INVALID_QUERY_ERROR));
        assert_eq!(classify_query("-f bestaudio"), Err(INVALID_QUERY_ERROR));
        assert_eq!(
            classify_query("Daft Punk\n--exec=id"),
            Err(INVALID_QUERY_ERROR)
        );
        assert_eq!(
            classify_query("Daft Punk\r\nVeridis"),
            Err(INVALID_QUERY_ERROR)
        );
        assert_eq!(
            classify_query("Daft Punk\0Veridis"),
            Err(INVALID_QUERY_ERROR)
        );
        let too_long_search = "a".repeat(201);
        assert_eq!(classify_query(&too_long_search), Err(INVALID_QUERY_ERROR));
        let too_long_url = format!("https://youtube.com/watch?v={}", "a".repeat(500));
        assert_eq!(classify_query(&too_long_url), Err(INVALID_QUERY_ERROR));
    }

    #[test]
    fn detect_format_from_ytdlp_never_marks_opus_or_aac_as_lossless() {
        let opus = AudioQuality::new(
            detect_format_from_ytdlp(Some("webm"), Some("opus")),
            Some(48_000),
            None,
            Some(160),
        );
        assert_eq!(opus.format, AudioFormat::Opus);
        assert!(!opus.is_lossless);

        let aac = AudioQuality::new(
            detect_format_from_ytdlp(Some("m4a"), Some("mp4a.40.2")),
            Some(44_100),
            None,
            Some(128),
        );
        assert_eq!(aac.format, AudioFormat::Aac);
        assert!(!aac.is_lossless);
    }

    fn make_temp_test_dir(prefix: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("{prefix}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("create temp test dir");
        dir
    }

    #[test]
    fn confine_rejects_paths_outside_cache_dir() {
        let root = make_temp_test_dir("ytdlp-confine-escape");
        let cache_dir = root.join("cache");
        std::fs::create_dir_all(&cache_dir).expect("create cache dir");

        let outside_file = root.join("secret.mp3");
        std::fs::write(&outside_file, b"secret").expect("write outside file");

        // Traversée relative ../secret.mp3
        let rel_err = resolve_and_confine_downloaded_file(&cache_dir, Path::new("../secret.mp3"))
            .expect_err("relative traversal must be rejected");
        assert_eq!(rel_err.to_string(), INVALID_DOWNLOAD_PATH_ERROR);
        assert!(outside_file.exists(), "outside file must never be deleted");

        // Chemin absolu hors cache_dir
        let abs_err = resolve_and_confine_downloaded_file(&cache_dir, &outside_file)
            .expect_err("absolute outside path must be rejected");
        assert_eq!(abs_err.to_string(), INVALID_DOWNLOAD_PATH_ERROR);
        assert!(outside_file.exists());

        #[cfg(unix)]
        {
            let etc_passwd = Path::new("/etc/passwd");
            if etc_passwd.exists() {
                let err = resolve_and_confine_downloaded_file(&cache_dir, etc_passwd)
                    .expect_err("/etc/passwd must be rejected");
                assert_eq!(err.to_string(), INVALID_DOWNLOAD_PATH_ERROR);
            }
        }

        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn confine_rejects_symlink_escaping_cache_dir() {
        use std::os::unix::fs::symlink;

        let root = make_temp_test_dir("ytdlp-confine-symlink");
        let cache_dir = root.join("cache");
        std::fs::create_dir_all(&cache_dir).expect("create cache dir");

        let outside_file = root.join("target.mp3");
        std::fs::write(&outside_file, b"secret").expect("write outside target");

        let link_path = cache_dir.join("escape.mp3");
        symlink(&outside_file, &link_path).expect("create symlink");

        let err = resolve_and_confine_downloaded_file(&cache_dir, &link_path)
            .expect_err("symlink pointing outside cache_dir must be rejected");
        assert_eq!(err.to_string(), INVALID_DOWNLOAD_PATH_ERROR);
        assert!(outside_file.exists());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn confine_accepts_valid_regular_audio_file_in_cache_dir() {
        let root = make_temp_test_dir("ytdlp-confine-valid");
        let cache_dir = root.join("cache");
        std::fs::create_dir_all(&cache_dir).expect("create cache dir");

        let audio_file = cache_dir.join("track123.M4A");
        std::fs::write(&audio_file, b"audio-bytes").expect("write valid audio file");

        let (confined, ext) = resolve_and_confine_downloaded_file(&cache_dir, &audio_file)
            .expect("valid regular audio file should be accepted");
        assert_eq!(ext, "m4a");
        assert_eq!(
            confined,
            std::fs::canonicalize(&audio_file).expect("canonical audio file")
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn confine_and_fallback_reject_disallowed_extension_and_format_selector_has_no_unconstrained_best()
    {
        use crate::p2p::ALLOWED_AUDIO_EXTENSIONS;

        let root = make_temp_test_dir("ytdlp-ext-check");
        let cache_dir = root.join("cache");
        std::fs::create_dir_all(&cache_dir).expect("create cache dir");

        // Fallback {id}.{ext} avec mp4 (absent de ALLOWED_AUDIO_EXTENSIONS) -> rejeté
        let fallback_err = build_fallback_cache_path(&cache_dir, Some("dQw4w9WgXcQ"), Some("mp4"))
            .expect_err("mp4 fallback must be rejected");
        assert_eq!(fallback_err.to_string(), UNSUPPORTED_AUDIO_FORMAT_ERROR);

        // Fichier mp4 dans cache_dir -> rejeté et supprimé
        let mp4_file = cache_dir.join("dQw4w9WgXcQ.mp4");
        std::fs::write(&mp4_file, b"video-container").expect("write mp4");
        let confine_err = resolve_and_confine_downloaded_file(&cache_dir, &mp4_file)
            .expect_err("mp4 file must be rejected");
        assert_eq!(confine_err.to_string(), UNSUPPORTED_AUDIO_FORMAT_ERROR);
        assert!(!mp4_file.exists(), "invalid downloaded file must be removed");

        // Vérifie le sélecteur de format : aucun `/best` sans contrainte audio,
        // et toutes les extensions ciblées appartiennent à ALLOWED_AUDIO_EXTENSIONS
        for branch in YTDLP_AUDIO_FORMAT_SELECTOR.split('/') {
            assert_ne!(branch, "best", "unconstrained /best fallback is forbidden");
            assert!(
                branch.starts_with("bestaudio[ext=") && branch.ends_with(']'),
                "each format branch must constrain bestaudio by extension: {branch}"
            );
            let ext = &branch["bestaudio[ext=".len()..branch.len() - 1];
            assert!(
                ALLOWED_AUDIO_EXTENSIONS.contains(&ext),
                "selector extension '{ext}' must be in ALLOWED_AUDIO_EXTENSIONS"
            );
            assert_ne!(ext, "mp4");
        }

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn media_resolver_uses_explicit_cache_dir_outside_temp_dir() {
        let custom_dir = PathBuf::from("/var/lib/los-rodillos-player/ytdlp-cache");
        let resolver = MediaResolver::new(custom_dir.clone(), MediaTools::new(PathBuf::from("tools")));
        assert_eq!(resolver.cache_dir(), custom_dir.as_path());
        assert!(!resolver.cache_dir().starts_with(std::env::temp_dir()));
    }

    #[test]
    fn song_names_come_from_youtube_music_only_when_complete() {
        let song = |json: &str| serde_json::from_str::<YtDlpMetadata>(json).expect("json").song();
        let found = song(
            r#"{"title":"Get Lucky","track":"Get Lucky","artists":["Daft Punk","Pharrell Williams"],
            "artist":"Daft Punk, Pharrell Williams","album":"Random Access Memories"}"#,
        )
        .expect("morceau reconnu");
        assert_eq!((found.artist.as_str(), found.title.as_str()), ("Daft Punk", "Get Lucky"));
        assert_eq!(found.album.as_deref(), Some("Random Access Memories"));
        assert!(song(r#"{"title":"Vidéo","uploader":"Chaîne","track":null,"artist":null}"#).is_none());
        assert!(song(r#"{"title":"Vidéo","artist":"Quelqu'un"}"#).is_none());
    }
}
