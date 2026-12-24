//! Persistance locale — Identité Iroh (`SecretKey`), carnet de salons (`channels.json`),
//! favoris (`favorites.json`) et réglages utilisateur (`settings.json`).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, Context, Result};
use iroh::{EndpointId, SecretKey};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::audio_input::InputChannels;
use crate::lastfm::LastfmAccount;
use crate::p2p::sanitize_audio_ext;
use crate::p2p_sync::RoomTicket;
use crate::room::{Track, MAX_QUEUE_LEN};

const SECRET_KEY_FILE: &str = "iroh_secret_key.bin";
const CHANNELS_FILE: &str = "channels.json";
const FAVORITES_FILE: &str = "favorites.json";
const SETTINGS_FILE: &str = "settings.json";
const LASTFM_FILE: &str = "lastfm.json";
/// Limite du cache disque LRU des pochettes validées : 100 Mo.
pub const COVER_CACHE_MAX_BYTES: u64 = 100 * 1024 * 1024;

/// Statistiques retournées après une passe de nettoyage LRU du cache disque.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CachePruneStats {
    pub removed_files: usize,
    pub freed_bytes: u64,
    pub remaining_bytes: u64,
}

/// Applique une politique LRU sur `cache_dir` : si la taille cumulée dépasse `max_bytes`,
/// supprime les fichiers les moins récemment utilisés jusqu'à repasser sous la limite.
pub fn enforce_lru_cache_limit(cache_dir: &Path, max_bytes: u64) -> Result<CachePruneStats> {
    if !cache_dir.exists() {
        return Ok(CachePruneStats::default());
    }

    let mut entries: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
    let mut total_bytes: u64 = 0;

    let read_dir = fs::read_dir(cache_dir)
        .with_context(|| format!("Lecture dossier cache LRU échouée: {}", cache_dir.display()))?;

    for item in read_dir.flatten() {
        let path = item.path();
        if !path.is_file() {
            continue;
        }
        let Ok(meta) = item.metadata() else {
            continue;
        };
        let len = meta.len();
        let last_used = meta
            .accessed()
            .or_else(|_| meta.modified())
            .unwrap_or(UNIX_EPOCH);
        total_bytes = total_bytes.saturating_add(len);
        entries.push((path, len, last_used));
    }

    if total_bytes <= max_bytes {
        return Ok(CachePruneStats {
            removed_files: 0,
            freed_bytes: 0,
            remaining_bytes: total_bytes,
        });
    }

    // Trie du plus ancien (LRU) au plus récent
    entries.sort_by_key(|(_, _, ts)| *ts);

    let mut removed_files = 0usize;
    let mut freed_bytes = 0u64;

    for (path, len, _) in entries {
        if total_bytes <= max_bytes {
            break;
        }
        if fs::remove_file(&path).is_ok() {
            total_bytes = total_bytes.saturating_sub(len);
            freed_bytes = freed_bytes.saturating_add(len);
            removed_files += 1;
        }
    }

    Ok(CachePruneStats {
        removed_files,
        freed_bytes,
        remaining_bytes: total_bytes,
    })
}

/// Langue de l'interface. Rust écrit en français, l'interface traduit (`src/lib/en.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    Fr,
    En,
}

/// Thème de l'interface. Son apparence est décrite dans `src/index.css`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Modern,
    Retro,
}

/// Réglages persistants de l'utilisateur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserSettings {
    /// Mode Confidentiel IP (activé par défaut) : force le routage par relais chiffrés Iroh.
    #[serde(default = "default_true")]
    pub privacy_relay_only: bool,
    /// Normalisation du volume entre sources locales (FLAC/WAV) et flux `yt-dlp`.
    #[serde(default)]
    pub audio_normalization: bool,
    /// Recherche en ligne asynchrone des pochettes manquantes pour les fichiers locaux.
    #[serde(default)]
    pub online_cover_lookup: bool,
    /// Garde une copie de chaque morceau joué dans `save_folder`. Sinon, tout est effacé.
    /// `None` : l'utilisateur n'a pas encore choisi, la question lui est posée au démarrage.
    #[serde(default)]
    pub keep_tracks: Option<bool>,
    /// Dossier d'enregistrement choisi par l'utilisateur.
    #[serde(default)]
    pub save_folder: Option<PathBuf>,
    /// Dossiers épinglés dans la fenêtre de choix de dossier.
    #[serde(default)]
    pub pinned_folders: Vec<PathBuf>,
    /// Mode sobre : retire les effets décoratifs de l'interface pour ménager le processeur.
    #[serde(default)]
    pub plain_mode: bool,
    /// Dernier pseudo utilisé dans le Lobby.
    #[serde(default)]
    pub username: Option<String>,
    /// `None` : langue du système.
    #[serde(default)]
    pub language: Option<Language>,
    #[serde(default)]
    pub theme: Theme,
    /// Dernier volume choisi, de 1 à 100 (le mode muet n'est pas retenu).
    #[serde(default = "default_volume_percent")]
    pub volume_percent: u8,
    /// Entrée son des lives. `None` : celle du système.
    #[serde(default)]
    pub input_device: Option<String>,
    #[serde(default)]
    pub input_channels: InputChannels,
    /// « M'entendre » : rejoue l'entrée ici pendant un live ou un test.
    #[serde(default)]
    pub monitor_input: bool,
    /// Sortie son. `None` : celle du système.
    #[serde(default)]
    pub output_device: Option<String>,
    /// Message d'accueil sur le téléchargement de `yt-dlp`, fermé par l'utilisateur.
    #[serde(default)]
    pub ytdlp_notice_hidden: bool,
}

const fn default_volume_percent() -> u8 {
    100
}

const fn default_true() -> bool {
    true
}

impl Default for UserSettings {
    fn default() -> Self {
        Self {
            privacy_relay_only: true,
            audio_normalization: false,
            online_cover_lookup: false,
            keep_tracks: None,
            save_folder: None,
            pinned_folders: Vec::new(),
            plain_mode: false,
            username: None,
            language: None,
            theme: Theme::default(),
            volume_percent: default_volume_percent(),
            input_device: None,
            input_channels: InputChannels::default(),
            monitor_input: false,
            output_device: None,
            ytdlp_notice_hidden: false,
        }
    }
}

/// Salon enregistré dans le carnet local (`channels.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedChannel {
    pub id: String,
    pub name: String,
    pub topic_id: String,
    /// Ticket complet `vinyl1:`, même si le salon a été rejoint avec un ticket court.
    pub ticket: String,
    /// Ticket court à partager, inconnu pour un salon enregistré par la version 0.2.0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    pub is_host: bool,
    pub is_public: bool,
    pub last_joined_at: u64,
    #[serde(default)]
    pub saved_queue: Vec<Track>,
    /// Empreinte Argon2id du mot de passe d'un salon hébergé ici, pour le rouvrir à l'identique.
    /// Ne quitte jamais cet ordinateur.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password_hash: Option<String>,
}

impl SavedChannel {
    /// Ticket affiché et copié : le court s'il est connu.
    pub fn shared_ticket(&self) -> &str {
        self.code.as_deref().unwrap_or(&self.ticket)
    }

    /// Vrai si cet ordinateur héberge le salon. Le ticket fait foi : une ancienne version
    /// notait « invité » l'hôte qui rejoignait son propre salon.
    pub fn is_hosted_by(&self, local_id: Option<EndpointId>) -> bool {
        self.is_host
            || RoomTicket::decode(&self.ticket)
                .is_ok_and(|ticket| local_id.is_some() && ticket.host_endpoint_id().ok() == local_id)
    }

    /// Vrai si le salon est protégé et que son mot de passe n'est pas connu ici.
    pub fn needs_password(&self) -> bool {
        self.password_hash.is_none()
            && RoomTicket::decode(&self.ticket).is_ok_and(|ticket| ticket.requires_password)
    }
}

/// Morceau sauvegardé dans les favoris locaux (`favorites.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FavoriteTrack {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub duration_ms: u64,
    pub source_url: Option<String>,
    pub quality_badge: String,
    pub added_by_name: String,
    pub saved_at: u64,
    /// Emplacement d'un fichier personnel de l'utilisateur, pour pouvoir le remettre.
    /// Ne quitte jamais cet ordinateur.
    #[serde(default)]
    pub file_path: Option<PathBuf>,
}

/// Horodatage UNIX (secondes) utilisé uniquement pour le tri local des salons et favoris
/// (jamais pour la synchronisation audio).
pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Gestionnaire de persistance local adossé à `app_data_dir()`.
#[derive(Debug, Clone)]
pub struct StorageManager {
    data_dir: PathBuf,
}

impl Default for StorageManager {
    fn default() -> Self {
        Self::new(std::env::temp_dir().join("los-rodillos-player-data"))
    }
}

impl StorageManager {
    pub fn new(data_dir: PathBuf) -> Self {
        Self { data_dir }
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// Dossier dédié au cache disque `iroh-blobs` (voir `track_budget`).
    pub fn blobs_cache_dir(&self) -> PathBuf {
        self.data_dir.join("blobs-cache")
    }

    /// Dossier parent des stores temporaires de session sur disque
    /// (évite `/tmp` souvent monté en RAM `tmpfs` sous Linux).
    pub fn blobs_sessions_dir(&self) -> PathBuf {
        self.data_dir.join("blobs-sessions")
    }

    /// Dossier dédié au cache temporaire de téléchargement média sous `app_data_dir`.
    pub fn ytdlp_cache_dir(&self) -> PathBuf {
        self.data_dir.join("ytdlp-cache")
    }

    /// Dossier des outils téléchargés par l'application (`yt-dlp`, moteur JavaScript).
    pub fn tools_dir(&self) -> PathBuf {
        self.data_dir.join("tools")
    }

    /// Dossier dédié au cache confiné des pochettes validées sous `app_data_dir`.
    pub fn covers_cache_dir(&self) -> PathBuf {
        self.data_dir.join("covers-cache")
    }

    /// Tout ce que l'application range elle-même dans `data_dir`, hors webview.
    pub fn own_entries(&self) -> Vec<PathBuf> {
        let mut entries = vec![
            self.blobs_cache_dir(),
            self.blobs_sessions_dir(),
            self.ytdlp_cache_dir(),
            self.tools_dir(),
            self.covers_cache_dir(),
        ];
        entries.extend(
            [SECRET_KEY_FILE, CHANNELS_FILE, FAVORITES_FILE, SETTINGS_FILE, LASTFM_FILE]
                .map(|name| self.data_dir.join(name)),
        );
        entries
    }

    /// Efface les morceaux reçus des autres membres ou téléchargés avec `yt-dlp` : hors du salon,
    /// l'application ne les relit jamais.
    pub fn clear_room_tracks(&self) -> usize {
        clear_dir(&self.blobs_cache_dir()) + clear_dir(&self.ytdlp_cache_dir())
    }

    /// Nettoie les dossiers temporaires de sessions précédentes restés orphelins.
    pub fn cleanup_orphaned_blob_sessions(&self) -> usize {
        let dir = self.blobs_sessions_dir();
        if !dir.exists() {
            return 0;
        }
        let Ok(entries) = fs::read_dir(&dir) else {
            return 0;
        };
        let mut removed = 0usize;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if fs::remove_dir_all(&path).is_ok() {
                    removed += 1;
                }
            } else if path.is_file() {
                let _ = fs::remove_file(&path);
            }
        }
        removed
    }

    fn ensure_dir(&self) -> Result<()> {
        fs::create_dir_all(&self.data_dir)
            .with_context(|| format!("Impossible de créer {}", self.data_dir.display()))
    }

    /// Écriture atomique via fichier temporaire + rename pour éviter toute corruption.
    /// Sous Unix, crée le fichier temporaire directement en mode `0o600` avant d'y écrire.
    fn write_atomic(&self, path: &Path, bytes: &[u8]) -> Result<()> {
        self.ensure_dir()?;
        let tmp_name = format!(
            ".{}.{}.tmp",
            path.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("data"),
            Uuid::new_v4().simple()
        );
        let tmp_path = self.data_dir.join(tmp_name);

        #[cfg(unix)]
        {
            use std::io::Write;
            use std::os::unix::fs::OpenOptionsExt;

            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&tmp_path)
                .with_context(|| format!("Création temporaire échouée: {}", tmp_path.display()))?;
            if let Err(err) = file.write_all(bytes) {
                let _ = fs::remove_file(&tmp_path);
                return Err(err).with_context(|| {
                    format!("Écriture temporaire échouée: {}", tmp_path.display())
                });
            }
        }

        #[cfg(not(unix))]
        {
            fs::write(&tmp_path, bytes)
                .with_context(|| format!("Écriture temporaire échouée: {}", tmp_path.display()))?;
        }

        if let Err(err) = fs::rename(&tmp_path, path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(err)
                .with_context(|| format!("Renommage atomique échoué vers {}", path.display()));
        }
        Ok(())
    }

    /// Charge la `SecretKey` Iroh persistante, ou en génère et sauvegarde une nouvelle.
    pub fn load_or_create_secret_key(&self) -> Result<SecretKey> {
        let path = self.data_dir.join(SECRET_KEY_FILE);
        if path.is_file() {
            #[cfg(unix)]
            enforce_secret_key_permissions(&path)?;

            let bytes = fs::read(&path)
                .with_context(|| format!("Lecture clé Iroh échouée: {}", path.display()))?;
            if bytes.len() == 32 {
                let mut key_bytes = [0u8; 32];
                key_bytes.copy_from_slice(&bytes);
                return Ok(SecretKey::from_bytes(&key_bytes));
            }
            tracing::warn!("Fichier clé Iroh corrompu ({} octets), régénération.", bytes.len());
        }

        // Génère 32 octets aléatoires cryptographiques via deux UUID v4 (OsRng interne à uuid::v4)
        let mut seed = [0u8; 32];
        seed[..16].copy_from_slice(Uuid::new_v4().as_bytes());
        seed[16..].copy_from_slice(Uuid::new_v4().as_bytes());
        let key = SecretKey::from_bytes(&seed);

        self.write_atomic(&path, &key.to_bytes())?;

        Ok(key)
    }

    /// Charge les réglages utilisateur (`settings.json`).
    pub fn load_settings(&self) -> UserSettings {
        let path = self.data_dir.join(SETTINGS_FILE);
        let Ok(raw) = fs::read_to_string(&path) else {
            return UserSettings::default();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    /// Sauvegarde les réglages utilisateur (`settings.json`).
    pub fn save_settings(&self, settings: &UserSettings) -> Result<()> {
        let path = self.data_dir.join(SETTINGS_FILE);
        let json = serde_json::to_vec_pretty(settings).context("Sérialisation settings.json")?;
        self.write_atomic(&path, &json)
    }

    /// Compte last.fm (`lastfm.json`), hors des réglages car il contient une clé de session.
    pub fn load_lastfm(&self) -> LastfmAccount {
        fs::read_to_string(self.data_dir.join(LASTFM_FILE))
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    pub fn save_lastfm(&self, account: &LastfmAccount) -> Result<()> {
        let json = serde_json::to_vec_pretty(account).context("Sérialisation lastfm.json")?;
        self.write_atomic(&self.data_dir.join(LASTFM_FILE), &json)
    }

    /// Charge le carnet des salons sauvegardés (`channels.json`), trié du plus récent au plus ancien.
    pub fn load_channels(&self) -> Vec<SavedChannel> {
        let path = self.data_dir.join(CHANNELS_FILE);
        let Ok(raw) = fs::read_to_string(&path) else {
            return Vec::new();
        };
        let mut channels: Vec<SavedChannel> = serde_json::from_str(&raw).unwrap_or_default();
        for channel in &mut channels {
            sanitize_saved_queue(&mut channel.saved_queue);
        }
        channels.sort_by(|a, b| b.last_joined_at.cmp(&a.last_joined_at));
        channels
    }

    /// Ajoute ou met à jour un salon dans `channels.json`.
    pub fn upsert_channel(&self, channel: SavedChannel) -> Result<Vec<SavedChannel>> {
        let mut channels = self.load_channels();
        if let Some(existing) = channels
            .iter_mut()
            .find(|c| c.id == channel.id || c.topic_id == channel.topic_id)
        {
            *existing = channel;
        } else {
            channels.push(channel);
        }
        channels.sort_by(|a, b| b.last_joined_at.cmp(&a.last_joined_at));
        let path = self.data_dir.join(CHANNELS_FILE);
        let json = serde_json::to_vec_pretty(&channels).context("Sérialisation channels.json")?;
        self.write_atomic(&path, &json)?;
        Ok(channels)
    }

    /// Supprime un salon du carnet local (`channels.json`).
    pub fn delete_channel(&self, channel_id: &str) -> Result<Vec<SavedChannel>> {
        let mut channels = self.load_channels();
        let before = channels.len();
        channels.retain(|c| c.id != channel_id);
        if channels.len() == before {
            return Err(anyhow!("Salon introuvable dans le carnet ({channel_id})"));
        }
        let path = self.data_dir.join(CHANNELS_FILE);
        let json = serde_json::to_vec_pretty(&channels).context("Sérialisation channels.json")?;
        self.write_atomic(&path, &json)?;
        Ok(channels)
    }

    /// Charge les favoris locaux (`favorites.json`), triés du plus récent au plus ancien.
    pub fn load_favorites(&self) -> Vec<FavoriteTrack> {
        let path = self.data_dir.join(FAVORITES_FILE);
        let Ok(raw) = fs::read_to_string(&path) else {
            return Vec::new();
        };
        let mut favs: Vec<FavoriteTrack> = serde_json::from_str(&raw).unwrap_or_default();
        favs.sort_by(|a, b| b.saved_at.cmp(&a.saved_at));
        favs
    }

    /// Ajoute ou retire un morceau des favoris locaux (`favorites.json`).
    /// Retourne `(est_favori, liste_mise_a_jour)`.
    pub fn toggle_favorite(&self, track: FavoriteTrack) -> Result<(bool, Vec<FavoriteTrack>)> {
        let mut favs = self.load_favorites();
        let existed = favs.iter().any(|f| f.id == track.id);
        if existed {
            favs.retain(|f| f.id != track.id);
        } else {
            favs.push(track);
        }
        favs.sort_by(|a, b| b.saved_at.cmp(&a.saved_at));
        let path = self.data_dir.join(FAVORITES_FILE);
        let json = serde_json::to_vec_pretty(&favs).context("Sérialisation favorites.json")?;
        self.write_atomic(&path, &json)?;
        Ok((!existed, favs))
    }
}

/// Vide un dossier sans le supprimer et retourne le nombre d'entrées effacées.
/// Une entrée impossible à effacer est ignorée : elle le sera au prochain passage.
fn clear_dir(dir: &Path) -> usize {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let mut removed = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        let ok = if ft.is_dir() {
            fs::remove_dir_all(&path).is_ok()
        } else {
            fs::remove_file(&path).is_ok()
        };
        if ok {
            removed += 1;
        }
    }
    removed
}

/// Resserre les permissions d'un fichier clé existant en `0o600` sous Unix si elles sont trop larges.
#[cfg(unix)]
fn enforce_secret_key_permissions(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let metadata = fs::metadata(path)
        .with_context(|| format!("Lecture des permissions échouée: {}", path.display()))?;
    let current_mode = metadata.permissions().mode() & 0o777;
    if current_mode & 0o177 != 0 {
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))
            .map_err(|err| {
                tracing::error!(
                    "Impossible de restreindre les permissions de {} (mode {:o}): {err}",
                    path.display(),
                    current_mode
                );
                err
            })
            .with_context(|| {
                format!(
                    "Impossible de restreindre les permissions de {}",
                    path.display()
                )
            })?;
    }
    Ok(())
}

/// Borne et sanitise la file sauvegardée d'un salon (`MAX_QUEUE_LEN`, `cover_url`, `file_ext`).
fn sanitize_saved_queue(queue: &mut Vec<Track>) {
    let mut sanitized = Vec::with_capacity(queue.len().min(MAX_QUEUE_LEN));
    for mut track in queue.drain(..) {
        if sanitized.len() >= MAX_QUEUE_LEN {
            break;
        }
        if let Some(ext) = track.file_ext.as_deref() {
            match sanitize_audio_ext(ext) {
                Ok(normalized) => {
                    track.file_ext = Some(normalized.to_string());
                }
                Err(_) => {
                    tracing::warn!(
                        "Morceau sauvegardé ignoré (extension audio invalide): {}",
                        track.id
                    );
                    continue;
                }
            }
        }
        track.sanitize_cover_url();
        track.sanitize_cover_blob();
        sanitized.push(track);
    }
    *queue = sanitized;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_storage() -> StorageManager {
        let dir = std::env::temp_dir().join(format!("los-rodillos-test-{}", Uuid::new_v4()));
        StorageManager::new(dir)
    }

    #[test]
    fn secret_key_persists_same_node_id_across_reloads() {
        let storage = temp_storage();
        let k1 = storage.load_or_create_secret_key().expect("create key");
        let k2 = storage.load_or_create_secret_key().expect("reload key");
        assert_eq!(k1.public(), k2.public());
        let _ = fs::remove_dir_all(storage.data_dir());
    }

    #[test]
    fn settings_default_enables_privacy_relay_only_and_persists() {
        let storage = temp_storage();
        let defaults = storage.load_settings();
        assert!(defaults.privacy_relay_only);
        assert!(!defaults.audio_normalization);
        assert!(!defaults.online_cover_lookup);

        let updated = UserSettings {
            privacy_relay_only: false,
            audio_normalization: true,
            online_cover_lookup: true,
            plain_mode: true,
            keep_tracks: Some(true),
            save_folder: Some(PathBuf::from("/home/nomaiden/Musique")),
            pinned_folders: vec![PathBuf::from("/home/nomaiden/Soirées")],
            username: Some("nomaiden".to_string()),
            language: Some(Language::En),
            theme: Theme::Retro,
            volume_percent: 40,
            input_device: Some("alsa_input.usb".to_string()),
            input_channels: InputChannels::Left,
            monitor_input: true,
            output_device: Some("Casque".to_string()),
            ytdlp_notice_hidden: true,
        };
        storage.save_settings(&updated).expect("save settings");
        assert_eq!(storage.load_settings(), updated);
        let _ = fs::remove_dir_all(storage.data_dir());
    }

    #[test]
    fn settings_legacy_json_without_online_cover_lookup_defaults_to_false() {
        let storage = temp_storage();
        fs::create_dir_all(storage.data_dir()).expect("create data dir");
        let legacy = r#"{
          "privacy_relay_only": true,
          "audio_normalization": true,
          "username": "nomaiden"
        }"#;
        fs::write(storage.data_dir().join(SETTINGS_FILE), legacy).expect("write legacy settings");

        let loaded = storage.load_settings();
        assert!(loaded.privacy_relay_only);
        assert!(loaded.audio_normalization);
        assert!(!loaded.online_cover_lookup);
        assert!(!loaded.plain_mode);
        assert!(loaded.keep_tracks.is_none());
        assert!(loaded.save_folder.is_none());
        assert!(loaded.language.is_none());
        assert_eq!(loaded.theme, Theme::Modern);
        assert_eq!(loaded.volume_percent, 100);
        assert_eq!(loaded.username.as_deref(), Some("nomaiden"));
        let _ = fs::remove_dir_all(storage.data_dir());
    }

    #[test]
    fn channels_upsert_sort_and_delete_roundtrip() {
        let storage = temp_storage();
        let c1 = SavedChannel {
            id: "ch-1".to_string(),
            name: "Studio A".to_string(),
            topic_id: "topic-a".to_string(),
            ticket: "vinyl1:aaa".to_string(),
            code: None,
            is_host: true,
            is_public: false,
            last_joined_at: 100,
            saved_queue: Vec::new(),
            password_hash: None,
        };
        let c2 = SavedChannel {
            id: "ch-2".to_string(),
            name: "Club Public".to_string(),
            topic_id: "topic-b".to_string(),
            ticket: "vinyl1:bbb".to_string(),
            code: None,
            is_host: false,
            is_public: true,
            last_joined_at: 200,
            saved_queue: Vec::new(),
            password_hash: None,
        };
        storage.upsert_channel(c1).expect("upsert c1");
        let list = storage.upsert_channel(c2).expect("upsert c2");
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, "ch-2");

        let after_delete = storage.delete_channel("ch-2").expect("delete c2");
        assert_eq!(after_delete.len(), 1);
        assert_eq!(after_delete[0].id, "ch-1");
        let _ = fs::remove_dir_all(storage.data_dir());
    }

    #[test]
    fn saved_channel_recognizes_own_room_and_unknown_password() {
        let owner = SecretKey::from_bytes(&[7; 32]).public();
        let friend = SecretKey::from_bytes(&[8; 32]).public();
        let channel = |requires_password: bool| SavedChannel {
            id: "ch".to_string(),
            name: "Studio".to_string(),
            topic_id: "ch".to_string(),
            ticket: RoomTicket::with_options(
                iroh_gossip::TopicId::from_bytes([1; 32]),
                owner,
                "Studio".to_string(),
                false,
                requires_password,
                None,
            )
            .encode()
            .expect("ticket"),
            code: None,
            is_host: false,
            is_public: false,
            last_joined_at: 1,
            saved_queue: Vec::new(),
            password_hash: None,
        };

        assert!(channel(false).is_hosted_by(Some(owner)));
        assert!(!channel(false).is_hosted_by(Some(friend)));
        assert!(!channel(false).is_hosted_by(None));

        assert!(!channel(false).needs_password());
        let mut protected = channel(true);
        assert!(protected.needs_password());
        protected.password_hash = Some("$argon2id$...".to_string());
        assert!(!protected.needs_password());
    }

    #[test]
    fn favorites_toggle_add_and_remove() {
        let storage = temp_storage();
        let fav = FavoriteTrack {
            id: "track-1".to_string(),
            title: "Veridis Quo".to_string(),
            artist: "Daft Punk".to_string(),
            duration_ms: 345_000,
            source_url: None,
            quality_badge: "LOSSLESS FLAC 44.1kHz".to_string(),
            added_by_name: "nomaiden".to_string(),
            saved_at: 500,
            file_path: None,
        };

        let (added, list1) = storage.toggle_favorite(fav.clone()).expect("add fav");
        assert!(added);
        assert_eq!(list1.len(), 1);

        let (added_again, list2) = storage.toggle_favorite(fav).expect("remove fav");
        assert!(!added_again);
        assert!(list2.is_empty());
        let _ = fs::remove_dir_all(storage.data_dir());
    }

    #[test]
    fn lru_cache_prunes_oldest_files_when_exceeding_budget() {
        let dir = std::env::temp_dir().join(format!("los-rodillos-lru-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create cache dir");

        let f1 = dir.join("old.bin");
        let f2 = dir.join("mid.bin");
        let f3 = dir.join("new.bin");

        fs::write(&f1, vec![1u8; 300]).expect("write f1");
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(&f2, vec![2u8; 300]).expect("write f2");
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(&f3, vec![3u8; 300]).expect("write f3");

        // Total = 900 octets, limite = 650 octets -> seul `old.bin` doit être évincé
        let stats = enforce_lru_cache_limit(&dir, 650).expect("prune lru");
        assert_eq!(stats.removed_files, 1);
        assert_eq!(stats.freed_bytes, 300);
        assert_eq!(stats.remaining_bytes, 600);
        assert!(!f1.exists());
        assert!(f2.exists());
        assert!(f3.exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cleanup_orphaned_blob_sessions_removes_leftover_session_dirs() {
        let storage = temp_storage();
        let sessions_dir = storage.blobs_sessions_dir();
        let orphan_a = sessions_dir.join("session-a");
        let orphan_b = sessions_dir.join("session-b");
        fs::create_dir_all(&orphan_a).expect("create orphan a");
        fs::create_dir_all(&orphan_b).expect("create orphan b");
        fs::write(orphan_a.join("blobs.db"), b"dummy").expect("write dummy");

        let removed = storage.cleanup_orphaned_blob_sessions();
        assert_eq!(removed, 2);
        assert!(!orphan_a.exists());
        assert!(!orphan_b.exists());

        let _ = fs::remove_dir_all(storage.data_dir());
    }

    #[test]
    fn ytdlp_cache_dir_lives_under_data_dir_and_cleanup_handles_missing_or_populated_dir() {
        let custom_data_dir = PathBuf::from("/var/lib/los-rodillos-test-data");
        let custom_storage = StorageManager::new(custom_data_dir.clone());
        let cache_dir = custom_storage.ytdlp_cache_dir();
        assert_eq!(cache_dir, custom_data_dir.join("ytdlp-cache"));
        assert!(!cache_dir.starts_with(std::env::temp_dir()));

        let storage = temp_storage();
        // Ne doit pas échouer si les dossiers n'existent pas encore
        assert_eq!(storage.clear_room_tracks(), 0);

        let ytdlp_dir = storage.ytdlp_cache_dir();
        fs::create_dir_all(&ytdlp_dir).expect("create ytdlp cache dir");
        let orphan_file = ytdlp_dir.join("orphan.part");
        let orphan_sub = ytdlp_dir.join("nested");
        fs::write(&orphan_file, b"partial").expect("write orphan file");
        fs::create_dir_all(&orphan_sub).expect("create nested dir");
        fs::write(orphan_sub.join("tmp.m4a"), b"audio").expect("write nested file");

        let received = storage.blobs_cache_dir().join("track.flac");
        let cover = storage.covers_cache_dir().join("cover.jpg");
        for path in [&received, &cover] {
            fs::create_dir_all(path.parent().expect("parent")).expect("create dir");
            fs::write(path, b"x").expect("write file");
        }

        assert_eq!(storage.clear_room_tracks(), 3);
        assert!(!received.exists());
        assert!(cover.exists());
        assert!(!orphan_file.exists());
        assert!(!orphan_sub.exists());

        let _ = fs::remove_dir_all(storage.data_dir());
    }

    #[cfg(unix)]
    #[test]
    fn secret_key_is_created_with_0600_and_tightens_existing_0644_file() {
        use std::os::unix::fs::PermissionsExt;

        let storage = temp_storage();
        let key_path = storage.data_dir().join(SECRET_KEY_FILE);

        let k1 = storage.load_or_create_secret_key().expect("create key");
        let mode_created = fs::metadata(&key_path)
            .expect("metadata created")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode_created, 0o600);

        // Élargit artificiellement les permissions à 0o644 puis recharge
        fs::set_permissions(&key_path, fs::Permissions::from_mode(0o644))
            .expect("set 0644");
        let k2 = storage.load_or_create_secret_key().expect("reload key");
        assert_eq!(k1.public(), k2.public());

        let mode_reloaded = fs::metadata(&key_path)
            .expect("metadata reloaded")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode_reloaded, 0o600);

        let _ = fs::remove_dir_all(storage.data_dir());
    }

    #[test]
    fn load_channels_truncates_saved_queue_and_sanitizes_cover_url_and_file_ext() {
        use crate::room::{AudioFormat, AudioQuality, TrackSource};

        let storage = temp_storage();
        let make_track = |idx: usize, cover_url: Option<&str>, file_ext: Option<&str>| Track {
            id: Uuid::new_v4(),
            title: format!("Track {idx}"),
            artist: "Artist".to_string(),
            duration_ms: 180_000,
            source: TrackSource::LocalFile,
            quality: AudioQuality::new(AudioFormat::Flac, Some(44_100), Some(16), None),
            song: None,
            source_url: None,
            cover_url: cover_url.map(|s| s.to_string()),
            cover_hash: None,
            cover_ext: None,
            blob_hash: None,
            file_ext: file_ext.map(|s| s.to_string()),
            live: None,
            added_by: "peer-1".to_string(),
            added_by_name: "Alice".to_string(),
        };

        let mut queue = Vec::new();
        // Entrée valide avec cover_url autorisée et extension en majuscules
        queue.push(make_track(
            0,
            Some("https://i.ytimg.com/vi/abc/hqdefault.jpg"),
            Some("FLAC"),
        ));
        // Entrée avec cover_url non autorisée -> neutralisée en None
        queue.push(make_track(
            1,
            Some("https://evil.example/tracker.png"),
            Some("mp3"),
        ));
        // Entrée corrompue avec file_ext path traversal -> écartée sans faire échouer le chargement
        queue.push(make_track(
            2,
            Some("https://i.ytimg.com/vi/abc/hqdefault.jpg"),
            Some("../sh"),
        ));
        // Entrée sans file_ext -> conservée
        queue.push(make_track(3, None, None));

        // Dépasse MAX_QUEUE_LEN
        for idx in 4..(MAX_QUEUE_LEN + 25) {
            queue.push(make_track(idx, None, Some("ogg")));
        }

        let channel = SavedChannel {
            id: "ch-sanitized".to_string(),
            name: "Salon Test".to_string(),
            topic_id: "topic-sanitized".to_string(),
            ticket: "vinyl1:aa".to_string(),
            code: None,
            is_host: true,
            is_public: false,
            last_joined_at: 1_000,
            saved_queue: queue,
            password_hash: None,
        };

        fs::create_dir_all(storage.data_dir()).expect("create data dir");
        let raw = serde_json::to_vec_pretty(&vec![channel]).expect("serialize channels");
        fs::write(storage.data_dir().join(CHANNELS_FILE), raw).expect("write channels.json");

        let loaded = storage.load_channels();
        assert_eq!(loaded.len(), 1);
        let q = &loaded[0].saved_queue;
        assert_eq!(q.len(), MAX_QUEUE_LEN);

        // Track 0 : cover_url conservée, file_ext normalisé en minuscules
        assert_eq!(q[0].title, "Track 0");
        assert_eq!(
            q[0].cover_url.as_deref(),
            Some("https://i.ytimg.com/vi/abc/hqdefault.jpg")
        );
        assert_eq!(q[0].file_ext.as_deref(), Some("flac"));

        // Track 1 : cover_url non autorisée neutralisée en None
        assert_eq!(q[1].title, "Track 1");
        assert_eq!(q[1].cover_url, None);
        assert_eq!(q[1].file_ext.as_deref(), Some("mp3"));

        // Track 2 a été écarté, donc q[2] est Track 3
        assert_eq!(q[2].title, "Track 3");
        assert_eq!(q[2].file_ext, None);

        let _ = fs::remove_dir_all(storage.data_dir());
    }

    #[test]
    fn load_channels_deserializes_legacy_json_without_cover_blob_fields() {
        let storage = temp_storage();
        fs::create_dir_all(storage.data_dir()).expect("create data dir");

        let legacy_json = r#"[
          {
            "id": "ch-legacy",
            "name": "Salon Ancien",
            "topic_id": "topic-legacy",
            "ticket": "vinyl1:aa",
            "is_host": true,
            "is_public": false,
            "last_joined_at": 1700000000,
            "saved_queue": [
              {
                "id": "11111111-1111-4111-8111-111111111111",
                "title": "Old Track",
                "artist": "Old Artist",
                "duration_ms": 200000,
                "source": "local_file",
                "quality": {
                  "format": "flac",
                  "sample_rate_hz": 44100,
                  "bit_depth": 16,
                  "bitrate_kbps": null,
                  "is_lossless": true
                },
                "cover_url": null,
                "blob_hash": "abc123",
                "file_ext": "flac",
                "added_by": "peer-1",
                "added_by_name": "Alice"
              }
            ]
          }
        ]"#;

        fs::write(storage.data_dir().join(CHANNELS_FILE), legacy_json)
            .expect("write legacy channels.json");

        let loaded = storage.load_channels();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].saved_queue.len(), 1);
        let track = &loaded[0].saved_queue[0];
        assert_eq!(track.title, "Old Track");
        assert_eq!(track.cover_hash, None);
        assert_eq!(track.cover_ext, None);

        let _ = fs::remove_dir_all(storage.data_dir());
    }
}
