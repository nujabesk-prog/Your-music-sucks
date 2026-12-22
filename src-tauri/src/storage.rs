//! Persistance locale — Identité Iroh (`SecretKey`), carnet de salons (`channels.json`),
//! favoris (`favorites.json`) et réglages utilisateur (`settings.json`).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, Context, Result};
use iroh::SecretKey;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::room::Track;

const SECRET_KEY_FILE: &str = "iroh_secret_key.bin";
const CHANNELS_FILE: &str = "channels.json";
const FAVORITES_FILE: &str = "favorites.json";
const SETTINGS_FILE: &str = "settings.json";
/// Limite du cache disque LRU `iroh-blobs` / médias : 2 Go.
pub const BLOB_CACHE_MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;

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

/// Réglages persistants de l'utilisateur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserSettings {
    /// Mode Confidentiel IP (activé par défaut) : force le routage par relais chiffrés Iroh.
    #[serde(default = "default_true")]
    pub privacy_relay_only: bool,
    /// Normalisation du volume entre sources locales (FLAC/WAV) et flux `yt-dlp`.
    #[serde(default)]
    pub audio_normalization: bool,
    /// Dernier pseudo utilisé dans le Lobby.
    #[serde(default)]
    pub username: Option<String>,
}

const fn default_true() -> bool {
    true
}

impl Default for UserSettings {
    fn default() -> Self {
        Self {
            privacy_relay_only: true,
            audio_normalization: false,
            username: None,
        }
    }
}

/// Salon enregistré dans le carnet local (`channels.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedChannel {
    pub id: String,
    pub name: String,
    pub topic_id: String,
    pub ticket: String,
    pub is_host: bool,
    pub is_public: bool,
    pub last_joined_at: u64,
    #[serde(default)]
    pub saved_queue: Vec<Track>,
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

    /// Dossier dédié au cache disque `iroh-blobs` (géré en LRU 2 Go à la Phase 3).
    pub fn blobs_cache_dir(&self) -> PathBuf {
        self.data_dir.join("blobs-cache")
    }

    fn ensure_dir(&self) -> Result<()> {
        fs::create_dir_all(&self.data_dir)
            .with_context(|| format!("Impossible de créer {}", self.data_dir.display()))
    }

    /// Écriture atomique via fichier temporaire + rename pour éviter toute corruption.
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
        fs::write(&tmp_path, bytes)
            .with_context(|| format!("Écriture temporaire échouée: {}", tmp_path.display()))?;
        fs::rename(&tmp_path, path)
            .with_context(|| format!("Renommage atomique échoué vers {}", path.display()))?;
        Ok(())
    }

    /// Charge la `SecretKey` Iroh persistante, ou en génère et sauvegarde une nouvelle.
    pub fn load_or_create_secret_key(&self) -> Result<SecretKey> {
        let path = self.data_dir.join(SECRET_KEY_FILE);
        if path.is_file() {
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

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
        }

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

    /// Charge le carnet des salons sauvegardés (`channels.json`), trié du plus récent au plus ancien.
    pub fn load_channels(&self) -> Vec<SavedChannel> {
        let path = self.data_dir.join(CHANNELS_FILE);
        let Ok(raw) = fs::read_to_string(&path) else {
            return Vec::new();
        };
        let mut channels: Vec<SavedChannel> = serde_json::from_str(&raw).unwrap_or_default();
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

        let updated = UserSettings {
            privacy_relay_only: false,
            audio_normalization: true,
            username: Some("nomaiden".to_string()),
        };
        storage.save_settings(&updated).expect("save settings");
        assert_eq!(storage.load_settings(), updated);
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
            is_host: true,
            is_public: false,
            last_joined_at: 100,
            saved_queue: Vec::new(),
        };
        let c2 = SavedChannel {
            id: "ch-2".to_string(),
            name: "Club Public".to_string(),
            topic_id: "topic-b".to_string(),
            ticket: "vinyl1:bbb".to_string(),
            is_host: false,
            is_public: true,
            last_joined_at: 200,
            saved_queue: Vec::new(),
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
}
