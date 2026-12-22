//! Media Resolver — Wrapper asynchrone `yt-dlp` et résolution oEmbed Spotify.
//!
//! Stratégie de distribution unifiée : l'hôte télécharge le flux audio brut sur disque
//! via `yt-dlp` afin de le lire via `symphonia` et le partager bit-exact via `iroh-blobs`.

use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use tokio::process::Command;

use crate::room::{AudioFormat, AudioQuality, TrackSource};

/// Statut de disponibilité de `yt-dlp` dans le `PATH`.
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
    uploader: Option<String>,
    #[serde(default)]
    channel: Option<String>,
    #[serde(default)]
    duration: Option<f64>,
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

/// Classification d'une requête utilisateur (`!play <query>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClassifiedQuery {
    SpotifyUrl(String),
    YouTubeUrl(String),
    SoundCloudUrl(String),
    Search(String),
}

pub fn classify_query(raw: &str) -> ClassifiedQuery {
    let q = raw.trim();
    let lower = q.to_ascii_lowercase();
    if lower.contains("open.spotify.com/") || lower.starts_with("spotify:") {
        ClassifiedQuery::SpotifyUrl(q.to_string())
    } else if lower.contains("youtube.com/") || lower.contains("youtu.be/") {
        ClassifiedQuery::YouTubeUrl(q.to_string())
    } else if lower.contains("soundcloud.com/") {
        ClassifiedQuery::SoundCloudUrl(q.to_string())
    } else {
        ClassifiedQuery::Search(q.to_string())
    }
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

/// Construit une commande `yt-dlp` sans flash de console sous Windows (`CREATE_NO_WINDOW`).
fn ytdlp_command() -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new("yt-dlp");
    #[cfg(target_os = "windows")]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Gestionnaire de résolution média (`yt-dlp` + Spotify oEmbed).
#[derive(Debug, Clone)]
pub struct MediaResolver {
    cache_dir: PathBuf,
    http: reqwest::Client,
}

impl Default for MediaResolver {
    fn default() -> Self {
        Self::new()
    }
}

impl MediaResolver {
    pub fn new() -> Self {
        let cache_dir = std::env::temp_dir().join("vinyl-p2p-cache");
        Self {
            cache_dir,
            http: reqwest::Client::new(),
        }
    }

    pub fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    /// Vérifie la présence de `yt-dlp` dans le `PATH`.
    pub async fn check_availability(&self) -> YtDlpStatus {
        let output = ytdlp_command().arg("--version").output().await;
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
            .context("Requête Spotify oEmbed échouée")?;

        if !resp.status().is_success() {
            return Err(anyhow!(
                "Spotify oEmbed a répondu avec le statut {}",
                resp.status()
            ));
        }

        resp.json::<SpotifyOEmbed>()
            .await
            .context("Décodage JSON Spotify oEmbed échoué")
    }

    /// Résout et télécharge le flux audio brut via `yt-dlp` dans le dossier cache.
    pub async fn resolve_and_download(&self, raw_query: &str) -> Result<ResolvedMedia> {
        tokio::fs::create_dir_all(&self.cache_dir)
            .await
            .with_context(|| format!("Création dossier cache {}", self.cache_dir.display()))?;

        let classified = classify_query(raw_query);
        let (ytdlp_target, source, spotify_meta) = match classified {
            ClassifiedQuery::SpotifyUrl(url) => {
                let oembed = self.resolve_spotify_oembed(&url).await?;
                let search = match &oembed.author_name {
                    Some(author) if !author.trim().is_empty() => {
                        format!("ytsearch1:{} {}", oembed.title, author)
                    }
                    _ => format!("ytsearch1:{}", oembed.title),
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

        // Préférence m4a/opus/bestaudio compatible symphonia (m4a/aac/mp3/ogg/opus)
        let out = ytdlp_command()
            .args([
                "-f",
                "bestaudio[ext=m4a]/bestaudio[ext=mp3]/bestaudio[ext=ogg]/bestaudio/best",
                "--no-playlist",
                "--no-warnings",
                "--print-json",
                "-o",
                &output_template,
                &ytdlp_target,
            ])
            .output()
            .await
            .context("Impossible d'exécuter yt-dlp (est-il installé dans le PATH ?)")?;

        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(anyhow!("yt-dlp a échoué : {stderr}"));
        }

        let stdout = String::from_utf8_lossy(&out.stdout);
        let json_line = stdout
            .lines()
            .rev()
            .find(|l| l.trim_start().starts_with('{'))
            .ok_or_else(|| anyhow!("Aucune métadonnée JSON renvoyée par yt-dlp"))?;

        let meta: YtDlpMetadata =
            serde_json::from_str(json_line).context("Parsing JSON yt-dlp échoué")?;

        let file_path = meta
            .filename
            .or(meta.underscore_filename)
            .map(PathBuf::from)
            .or_else(|| {
                let id = meta.id.as_deref()?;
                let ext = meta.ext.as_deref()?;
                Some(self.cache_dir.join(format!("{id}.{ext}")))
            })
            .ok_or_else(|| anyhow!("Chemin du fichier téléchargé introuvable dans la sortie yt-dlp"))?;

        if !file_path.exists() {
            return Err(anyhow!(
                "Le fichier téléchargé par yt-dlp n'existe pas : {}",
                file_path.display()
            ));
        }

        let format = detect_format_from_ytdlp(meta.ext.as_deref(), meta.acodec.as_deref());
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
            .or(meta.thumbnail);

        Ok(ResolvedMedia {
            file_path,
            title,
            artist,
            duration_ms,
            source,
            quality,
            cover_url,
            file_ext: meta.ext,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_query_handles_spotify_youtube_soundcloud_and_search() {
        assert_eq!(
            classify_query("https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT"),
            ClassifiedQuery::SpotifyUrl(
                "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT".to_string()
            )
        );
        assert_eq!(
            classify_query("https://youtu.be/dQw4w9WgXcQ"),
            ClassifiedQuery::YouTubeUrl("https://youtu.be/dQw4w9WgXcQ".to_string())
        );
        assert_eq!(
            classify_query("https://soundcloud.com/artist/track"),
            ClassifiedQuery::SoundCloudUrl("https://soundcloud.com/artist/track".to_string())
        );
        assert_eq!(
            classify_query("Daft Punk Veridis Quo"),
            ClassifiedQuery::Search("Daft Punk Veridis Quo".to_string())
        );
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
}
