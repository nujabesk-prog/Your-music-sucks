//! P2P Manager — Couche réseau Iroh (`iroh`, `iroh-gossip`, `iroh-blobs`),
//! Mode Confidentiel IP (relais chiffré uniquement via `clear_ip_transports`),
//! tickets sans IP, distribution bit-exact et synchronisation horloge monotone.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, Mutex};

use anyhow::{anyhow, Context, Result};
use bytes::Bytes;
use futures_lite::StreamExt;
use iroh::endpoint::presets;
use iroh::protocol::Router;
use iroh::{Endpoint, EndpointId, RelayMode, SecretKey};
use iroh_blobs::api::blobs::BlobStatus;
use iroh_blobs::api::downloader::DownloadProgressItem;
use iroh_blobs::store::fs::FsStore;
use iroh_blobs::{BlobsProtocol, Hash};
use iroh_gossip::{Gossip, GossipReceiver, GossipSender, TopicId};
use serde::{Deserialize, Serialize};
use tauri::async_runtime::JoinHandle;
use uuid::Uuid;

use crate::cover_art::{
    build_safe_cover_path, detect_cover_format, sanitize_cover_ext, MAX_COVER_SIZE_BYTES,
};
use crate::p2p_sync::{public_directory_topic_id, MonotonicClockSync, RoomTicket};
use crate::room::{GossipMessage, PeerId};

/// Taille maximale autorisée pour un blob audio transféré (250 Mo).
pub const MAX_BLOB_SIZE_BYTES: u64 = 250 * 1024 * 1024;

/// Vérifie qu'une taille de blob ne dépasse pas `MAX_BLOB_SIZE_BYTES`.
pub fn ensure_blob_size_within_limit(size_bytes: u64) -> Result<()> {
    if size_bytes > MAX_BLOB_SIZE_BYTES {
        return Err(anyhow!("Fichier trop volumineux."));
    }
    Ok(())
}

/// Extensions audio autorisées pour le cache de blobs P2P.
pub const ALLOWED_AUDIO_EXTENSIONS: &[&str] = &[
    "flac", "wav", "aiff", "aif", "mp3", "ogg", "opus", "m4a", "aac", "webm", "alac",
];

/// Valide et normalise en minuscules une extension de fichier audio reçue d'un pair.
/// Rejette tout séparateur de chemin, séquence `..`, espace, octet nul, chaîne vide ou extension inconnue.
pub fn sanitize_audio_ext(raw: &str) -> Result<&'static str> {
    if raw.is_empty()
        || raw.len() > 8
        || raw.contains('/')
        || raw.contains('\\')
        || raw.contains("..")
        || raw.contains('\0')
        || raw
            .chars()
            .any(|c| c.is_whitespace() || !c.is_ascii_alphanumeric())
    {
        return Err(anyhow!("Extension audio invalide."));
    }

    let lower = raw.to_ascii_lowercase();
    ALLOWED_AUDIO_EXTENSIONS
        .iter()
        .copied()
        .find(|&ext| ext == lower)
        .ok_or_else(|| anyhow!("Extension audio non prise en charge."))
}

/// Vérifie qu'un nom de fichier est composé d'un unique `Component::Normal`
/// et que le chemin généré reste strictement enfant direct de `cache_dir`.
pub fn validate_safe_cache_child(cache_dir: &Path, file_name: &str) -> Result<PathBuf> {
    let rel = Path::new(file_name);
    let mut components = rel.components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => {}
        _ => return Err(anyhow!("Nom de fichier de cache invalide.")),
    }

    let dest = cache_dir.join(rel);
    if dest.parent() != Some(cache_dir) {
        return Err(anyhow!("Chemin de destination hors du dossier cache."));
    }
    Ok(dest)
}

/// Construit un chemin de destination sûr dans `cache_dir` pour un morceau `track_id`.
pub fn build_safe_cache_track_path(
    cache_dir: &Path,
    track_id: Uuid,
    file_ext: Option<&str>,
) -> Result<PathBuf> {
    let ext = file_ext
        .ok_or_else(|| anyhow!("Extension audio manquante."))
        .and_then(sanitize_audio_ext)?;
    let file_name = format!("{track_id}.{ext}");
    validate_safe_cache_child(cache_dir, &file_name)
}

/// Statut de la connexion P2P affiché dans la TopBar.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum P2pStatus {
    #[default]
    Disconnected,
    Connecting,
    ConnectedDirect,
    ConnectedRelay,
}

/// Session Iroh active (hôte ou invité).
pub struct P2pSession {
    pub endpoint: Endpoint,
    pub router: Router,
    pub gossip: Gossip,
    pub store: FsStore,
    pub store_dir: PathBuf,
    pub gossip_sender: GossipSender,
    pub topic_id: TopicId,
    pub host_endpoint_id: EndpointId,
    pub privacy_relay_only: bool,
    pub clock: Arc<Mutex<MonotonicClockSync>>,
    pub peer_rtts_ms: Arc<Mutex<HashMap<PeerId, u64>>>,
    pub tasks: Vec<JoinHandle<()>>,
}

/// Construit un `Endpoint` Iroh avec l'identité persistante et le mode confidentialité IP.
pub async fn bind_iroh_endpoint(
    secret_key: SecretKey,
    privacy_relay_only: bool,
) -> Result<Endpoint> {
    let mut builder = Endpoint::builder(presets::N0)
        .secret_key(secret_key)
        .relay_mode(RelayMode::Default);

    // En mode confidentiel, on supprime tout transport IP direct :
    // le trafic passe exclusivement par les relais chiffrés Iroh et aucune IP n'est exposée.
    if privacy_relay_only {
        builder = builder.clear_ip_transports();
    }

    builder.bind().await.map_err(|e| {
        tracing::error!("Impossible de démarrer l'endpoint Iroh: {e}");
        anyhow!("Impossible d'initialiser la connexion.")
    })
}

/// Gestionnaire P2P Iroh (`iroh` + `iroh-gossip` + `iroh-blobs`).
#[derive(Default)]
pub struct P2pManager {
    status: P2pStatus,
    session: Option<P2pSession>,
}

impl P2pManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn status(&self) -> P2pStatus {
        self.status
    }

    pub fn set_status(&mut self, status: P2pStatus) {
        // En mode confidentiel IP, on ne passe jamais en statut "Direct".
        if self.is_privacy_relay_only() && status == P2pStatus::ConnectedDirect {
            self.status = P2pStatus::ConnectedRelay;
        } else {
            self.status = status;
        }
    }

    pub fn is_active(&self) -> bool {
        self.session.is_some()
    }

    pub fn is_privacy_relay_only(&self) -> bool {
        self.session
            .as_ref()
            .map(|s| s.privacy_relay_only)
            .unwrap_or(true)
    }

    pub fn local_endpoint_id(&self) -> Option<EndpointId> {
        self.session.as_ref().map(|s| s.endpoint.id())
    }

    pub fn host_endpoint_id(&self) -> Option<EndpointId> {
        self.session.as_ref().map(|s| s.host_endpoint_id)
    }

    pub fn set_host_endpoint_id(&mut self, new_host: EndpointId) {
        if let Some(ref mut sess) = self.session {
            sess.host_endpoint_id = new_host;
        }
    }

    pub fn topic_id(&self) -> Option<TopicId> {
        self.session.as_ref().map(|s| s.topic_id)
    }

    pub fn gossip_clone(&self) -> Option<Gossip> {
        self.session.as_ref().map(|s| s.gossip.clone())
    }

    pub fn clock(&self) -> Option<Arc<Mutex<MonotonicClockSync>>> {
        self.session.as_ref().map(|s| Arc::clone(&s.clock))
    }

    pub fn peer_rtts(&self) -> Option<Arc<Mutex<HashMap<PeerId, u64>>>> {
        self.session.as_ref().map(|s| Arc::clone(&s.peer_rtts_ms))
    }

    pub fn register_task(&mut self, handle: JoinHandle<()>) {
        if let Some(ref mut sess) = self.session {
            sess.tasks.push(handle);
        }
    }

    /// Démarre un nœud Iroh en tant qu'hôte, crée un topic Gossip et retourne le ticket de salon.
    pub async fn start_host(
        &mut self,
        room_name: &str,
        secret_key: SecretKey,
        privacy_relay_only: bool,
        is_public: bool,
        requires_password: bool,
        sessions_root_dir: &Path,
    ) -> Result<(EndpointId, TopicId, String, GossipReceiver)> {
        self.shutdown().await;
        self.status = P2pStatus::Connecting;

        let endpoint = bind_iroh_endpoint(secret_key, privacy_relay_only).await?;
        let relay_url = endpoint
            .addr()
            .relay_urls()
            .next()
            .map(|u| u.to_string());

        tokio::fs::create_dir_all(sessions_root_dir)
            .await
            .map_err(|e| {
                tracing::error!(
                    "Impossible de créer le dossier de sessions {}: {e}",
                    sessions_root_dir.display()
                );
                anyhow!("Impossible d'ouvrir le stockage local.")
            })?;
        let store_dir = sessions_root_dir.join(format!("session-{}", Uuid::new_v4()));
        let store = FsStore::load(&store_dir).await.map_err(|e| {
            tracing::error!("Initialisation iroh-blobs FsStore échouée: {e}");
            anyhow!("Impossible d'ouvrir le stockage local.")
        })?;

        let gossip = Gossip::builder().spawn(endpoint.clone());
        let blobs = BlobsProtocol::new(&store, None);

        let router = Router::builder(endpoint.clone())
            .accept(iroh_gossip::ALPN, gossip.clone())
            .accept(iroh_blobs::ALPN, blobs)
            .spawn();

        let mut topic_bytes = [0u8; 32];
        topic_bytes[..16].copy_from_slice(Uuid::new_v4().as_bytes());
        topic_bytes[16..].copy_from_slice(Uuid::new_v4().as_bytes());
        let topic_id = TopicId::from_bytes(topic_bytes);

        let topic = match gossip.subscribe(topic_id, vec![]).await {
            Ok(t) => t,
            Err(e) => {
                let _ = router.shutdown().await;
                drop(store);
                let _ = tokio::fs::remove_dir_all(&store_dir).await;
                tracing::error!("Souscription iroh-gossip hôte échouée: {e}");
                return Err(anyhow!("Impossible de rejoindre les échanges du salon."));
            }
        };
        let (gossip_sender, gossip_receiver) = topic.split();

        let host_id = endpoint.id();
        // Le ticket ne contient JAMAIS d'adresse IP directe.
        let ticket = RoomTicket::with_options(
            topic_id,
            host_id,
            room_name.to_string(),
            is_public,
            requires_password,
            relay_url,
        )
        .encode()?;

        self.status = if privacy_relay_only {
            P2pStatus::ConnectedRelay
        } else {
            P2pStatus::ConnectedDirect
        };

        self.session = Some(P2pSession {
            endpoint,
            router,
            gossip,
            store,
            store_dir,
            gossip_sender,
            topic_id,
            host_endpoint_id: host_id,
            privacy_relay_only,
            clock: Arc::new(Mutex::new(MonotonicClockSync::new())),
            peer_rtts_ms: Arc::new(Mutex::new(HashMap::new())),
            tasks: Vec::new(),
        });

        Ok((host_id, topic_id, ticket, gossip_receiver))
    }

    /// Rejoint un salon existant à partir d'un ticket `vinyl1:...`.
    pub async fn join_with_ticket(
        &mut self,
        raw_ticket: &str,
        secret_key: SecretKey,
        privacy_relay_only: bool,
        sessions_root_dir: &Path,
    ) -> Result<(EndpointId, RoomTicket, GossipReceiver)> {
        self.shutdown().await;
        self.status = P2pStatus::Connecting;

        let ticket = RoomTicket::decode(raw_ticket)?;
        let host_id = ticket.host_endpoint_id()?;
        let topic_id = ticket.topic_id();

        let endpoint = bind_iroh_endpoint(secret_key, privacy_relay_only).await?;

        tokio::fs::create_dir_all(sessions_root_dir)
            .await
            .map_err(|e| {
                tracing::error!(
                    "Impossible de créer le dossier de sessions {}: {e}",
                    sessions_root_dir.display()
                );
                anyhow!("Impossible d'ouvrir le stockage local.")
            })?;
        let store_dir = sessions_root_dir.join(format!("session-{}", Uuid::new_v4()));
        let store = FsStore::load(&store_dir).await.map_err(|e| {
            tracing::error!("Initialisation iroh-blobs FsStore échouée: {e}");
            anyhow!("Impossible d'ouvrir le stockage local.")
        })?;

        let gossip = Gossip::builder().spawn(endpoint.clone());
        let blobs = BlobsProtocol::new(&store, None);

        let router = Router::builder(endpoint.clone())
            .accept(iroh_gossip::ALPN, gossip.clone())
            .accept(iroh_blobs::ALPN, blobs)
            .spawn();

        let topic = match gossip.subscribe(topic_id, vec![host_id]).await {
            Ok(t) => t,
            Err(e) => {
                let _ = router.shutdown().await;
                drop(store);
                let _ = tokio::fs::remove_dir_all(&store_dir).await;
                tracing::error!("Souscription iroh-gossip invité échouée: {e}");
                return Err(anyhow!("Impossible de rejoindre les échanges du salon."));
            }
        };
        let (gossip_sender, gossip_receiver) = topic.split();

        let local_id = endpoint.id();
        self.status = P2pStatus::ConnectedRelay;
        self.session = Some(P2pSession {
            endpoint,
            router,
            gossip,
            store,
            store_dir,
            gossip_sender,
            topic_id,
            host_endpoint_id: host_id,
            privacy_relay_only,
            clock: Arc::new(Mutex::new(MonotonicClockSync::new())),
            peer_rtts_ms: Arc::new(Mutex::new(HashMap::new())),
            tasks: Vec::new(),
        });

        Ok((local_id, ticket, gossip_receiver))
    }

    /// Souscrit au topic global d'annuaire public sur la session active (pour diffuser l'annonce hôte).
    pub async fn subscribe_public_directory(&self) -> Result<GossipSender> {
        let sess = self
            .session
            .as_ref()
            .ok_or_else(|| anyhow!("Aucune session active."))?;
        let topic = sess
            .gossip
            .subscribe(public_directory_topic_id(), vec![])
            .await
            .map_err(|e| {
                tracing::error!("Souscription annuaire public échouée: {e}");
                anyhow!("Impossible de rejoindre l'annuaire public.")
            })?;
        let (sender, _rx) = topic.split();
        Ok(sender)
    }

    /// Diffuse un `GossipMessage` sérialisé en JSON sur le topic du salon.
    pub async fn broadcast(&self, msg: &GossipMessage) -> Result<()> {
        let Some(ref sess) = self.session else {
            return Ok(());
        };
        let payload = serde_json::to_vec(msg).context("Sérialisation GossipMessage échouée")?;
        sess.gossip_sender
            .broadcast(Bytes::from(payload))
            .await
            .map_err(|e| anyhow!("Diffusion iroh-gossip échouée: {e}"))
    }

    pub fn sender_clone(&self) -> Option<GossipSender> {
        self.session.as_ref().map(|s| s.gossip_sender.clone())
    }

    /// Ingère un fichier local dans `iroh-blobs` sans recompression (transfert bit-exact).
    pub async fn share_file(&self, path: &Path) -> Result<String> {
        let sess = self
            .session
            .as_ref()
            .ok_or_else(|| anyhow!("Aucune session active."))?;
        let abs = std::fs::canonicalize(path)
            .with_context(|| format!("Chemin canonique introuvable pour {}", path.display()))?;
        let tag = sess
            .store
            .blobs()
            .add_path(&abs)
            .await
            .map_err(|e| anyhow!("Ajout iroh-blobs échoué: {e}"))?;
        Ok(tag.hash.to_string())
    }

    /// Télécharge un blob bit-exact depuis les pairs fournisseurs et l'exporte dans `cache_dir`
    /// après validation stricte de `file_ext` et confinement dans le dossier de cache.
    pub async fn download_blob_to_file(
        &self,
        hash_str: &str,
        providers: Vec<EndpointId>,
        cache_dir: &Path,
        track_id: Uuid,
        file_ext: Option<&str>,
    ) -> Result<PathBuf> {
        let sess = self
            .session
            .as_ref()
            .ok_or_else(|| anyhow!("Aucune session active."))?;
        let hash = Hash::from_str(hash_str).map_err(|e| {
            tracing::warn!("Hash BLAKE3 invalide ({hash_str}): {e}");
            anyhow!("Identifiant de fichier invalide.")
        })?;

        let dest_path = build_safe_cache_track_path(cache_dir, track_id, file_ext)?;

        tokio::fs::create_dir_all(cache_dir).await?;
        let canonical_cache = tokio::fs::canonicalize(cache_dir).await?;
        let file_name = dest_path
            .file_name()
            .ok_or_else(|| anyhow!("Nom de fichier de cache invalide."))?;
        let verified_dest = canonical_cache.join(file_name);
        if verified_dest.parent() != Some(canonical_cache.as_path()) {
            return Err(anyhow!("Chemin de destination hors du dossier cache."));
        }

        let downloader = sess.store.downloader(&sess.endpoint);
        let mut progress = downloader
            .download(hash, providers)
            .stream()
            .await
            .map_err(|e| {
                tracing::warn!("Téléchargement iroh-blobs échoué: {e}");
                anyhow!("Impossible de télécharger le fichier audio.")
            })?;

        while let Some(item) = progress.next().await {
            match item {
                DownloadProgressItem::Progress(bytes) => {
                    if let Err(err) = ensure_blob_size_within_limit(bytes) {
                        drop(progress);
                        let _ = tokio::fs::remove_file(&verified_dest).await;
                        return Err(err);
                    }
                }
                DownloadProgressItem::Error(e) => {
                    let _ = tokio::fs::remove_file(&verified_dest).await;
                    tracing::warn!("Téléchargement iroh-blobs échoué: {e}");
                    return Err(anyhow!("Impossible de télécharger le fichier audio."));
                }
                DownloadProgressItem::DownloadError => {
                    let _ = tokio::fs::remove_file(&verified_dest).await;
                    return Err(anyhow!("Téléchargement interrompu."));
                }
                _ => {}
            }
        }

        // Vérification stricte de la taille du blob complet avant tout export sur disque.
        match sess.store.blobs().status(hash).await {
            Ok(BlobStatus::Complete { size }) => {
                if let Err(err) = ensure_blob_size_within_limit(size) {
                    let _ = tokio::fs::remove_file(&verified_dest).await;
                    return Err(err);
                }
            }
            Ok(BlobStatus::Partial { size }) => {
                if let Some(sz) = size {
                    if let Err(err) = ensure_blob_size_within_limit(sz) {
                        let _ = tokio::fs::remove_file(&verified_dest).await;
                        return Err(err);
                    }
                }
                let _ = tokio::fs::remove_file(&verified_dest).await;
                return Err(anyhow!("Téléchargement incomplet."));
            }
            Ok(BlobStatus::NotFound) => {
                return Err(anyhow!("Fichier introuvable après téléchargement."));
            }
            Err(e) => {
                tracing::warn!("Impossible de vérifier la taille du fichier: {e}");
                return Err(anyhow!("Impossible de vérifier le fichier audio."));
            }
        }

        if let Err(e) = sess.store.blobs().export(hash, &verified_dest).await {
            let _ = tokio::fs::remove_file(&verified_dest).await;
            tracing::error!("Export iroh-blobs vers disque échoué: {e}");
            return Err(anyhow!("Impossible d'enregistrer le fichier audio."));
        }

        Ok(verified_dest)
    }

    /// Télécharge une pochette via `iroh-blobs` et l'enregistre dans le dossier confiné
    /// `covers_dir` uniquement après validation stricte de `cover_ext`, de la taille (<= 5 Mo)
    /// et des *magic bytes* réels (qui doivent correspondre à `cover_ext`).
    pub async fn download_cover_blob(
        &self,
        hash_str: &str,
        providers: Vec<EndpointId>,
        covers_dir: &Path,
        track_id: Uuid,
        cover_ext: Option<&str>,
    ) -> Result<PathBuf> {
        let sess = self
            .session
            .as_ref()
            .ok_or_else(|| anyhow!("Aucune session active."))?;
        let expected_ext = cover_ext
            .ok_or_else(|| anyhow!("Extension d'image manquante."))
            .and_then(sanitize_cover_ext)?;
        let hash = Hash::from_str(hash_str).map_err(|e| {
            tracing::warn!("Hash BLAKE3 pochette invalide ({hash_str}): {e}");
            anyhow!("Identifiant d'image invalide.")
        })?;

        tokio::fs::create_dir_all(covers_dir).await?;
        let canonical_covers = tokio::fs::canonicalize(covers_dir).await?;
        let verified_dest =
            build_safe_cover_path(&canonical_covers, track_id, Some(expected_ext))?;
        if verified_dest.parent() != Some(canonical_covers.as_path()) {
            return Err(anyhow!("Chemin d'image hors du dossier cache."));
        }

        let downloader = sess.store.downloader(&sess.endpoint);
        let mut progress = downloader
            .download(hash, providers)
            .stream()
            .await
            .map_err(|e| {
                tracing::debug!("Téléchargement pochette iroh-blobs échoué: {e}");
                anyhow!("Impossible de télécharger l'image.")
            })?;

        let max_bytes = MAX_COVER_SIZE_BYTES as u64;
        while let Some(item) = progress.next().await {
            match item {
                DownloadProgressItem::Progress(bytes) => {
                    if bytes > max_bytes {
                        drop(progress);
                        return Err(anyhow!("Image trop volumineuse."));
                    }
                }
                DownloadProgressItem::Error(e) => {
                    tracing::debug!("Téléchargement pochette iroh-blobs échoué: {e}");
                    return Err(anyhow!("Impossible de télécharger l'image."));
                }
                DownloadProgressItem::DownloadError => {
                    return Err(anyhow!("Téléchargement d'image interrompu."));
                }
                _ => {}
            }
        }

        match sess.store.blobs().status(hash).await {
            Ok(BlobStatus::Complete { size }) => {
                if size == 0 || size > max_bytes {
                    return Err(anyhow!("Taille d'image invalide."));
                }
            }
            Ok(BlobStatus::Partial { .. }) | Ok(BlobStatus::NotFound) => {
                return Err(anyhow!("Téléchargement d'image incomplet."));
            }
            Err(e) => {
                tracing::debug!("Impossible de vérifier la taille de l'image: {e}");
                return Err(anyhow!("Impossible de vérifier l'image."));
            }
        }

        let tmp_path = canonical_covers.join(format!(".{track_id}.{}.tmp", Uuid::new_v4().simple()));
        if let Err(e) = sess.store.blobs().export(hash, &tmp_path).await {
            let _ = tokio::fs::remove_file(&tmp_path).await;
            tracing::debug!("Export pochette iroh-blobs échoué: {e}");
            return Err(anyhow!("Impossible d'enregistrer l'image."));
        }

        let bytes = match tokio::fs::read(&tmp_path).await {
            Ok(b) => b,
            Err(e) => {
                let _ = tokio::fs::remove_file(&tmp_path).await;
                return Err(e.into());
            }
        };

        let Some(detected) = detect_cover_format(&bytes) else {
            let _ = tokio::fs::remove_file(&tmp_path).await;
            return Err(anyhow!("Signature d'image rejetée."));
        };

        if detected.ext() != expected_ext {
            let _ = tokio::fs::remove_file(&tmp_path).await;
            return Err(anyhow!("Type d'image réel incohérent avec l'extension déclarée."));
        }

        if let Err(e) = tokio::fs::rename(&tmp_path, &verified_dest).await {
            let _ = tokio::fs::remove_file(&tmp_path).await;
            return Err(e.into());
        }

        let canonical_dest = tokio::fs::canonicalize(&verified_dest).await?;
        if !canonical_dest.is_file() || !canonical_dest.starts_with(&canonical_covers) {
            let _ = tokio::fs::remove_file(&verified_dest).await;
            return Err(anyhow!("Chemin d'image hors du dossier confiné."));
        }

        Ok(canonical_dest)
    }

    /// Ferme proprement le routeur Iroh, les tâches de fond et le store temporaire.
    pub async fn shutdown(&mut self) {
        if let Some(sess) = self.session.take() {
            for task in sess.tasks {
                task.abort();
            }
            let _ = sess.router.shutdown().await;
            drop(sess.store);
            let _ = tokio::fs::remove_dir_all(&sess.store_dir).await;
        }
        self.status = P2pStatus::Disconnected;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_audio_ext_accepts_known_audio_extensions() {
        for &ext in ALLOWED_AUDIO_EXTENSIONS {
            assert_eq!(sanitize_audio_ext(ext).ok(), Some(ext));
            let upper = ext.to_ascii_uppercase();
            assert_eq!(sanitize_audio_ext(&upper).ok(), Some(ext));
        }
    }

    #[test]
    fn sanitize_audio_ext_rejects_path_traversal_and_invalid_values() {
        let malicious = [
            "../../etc/passwd",
            "/tmp/x",
            "flac/../../a",
            r"a\b",
            "",
            "flacflacx",
            "flac ",
            " flac",
            "flac\0",
            "..",
            "exe",
            "sh",
            "bin",
        ];
        for bad in malicious {
            assert!(
                sanitize_audio_ext(bad).is_err(),
                "file_ext '{bad}' aurait dû être rejeté"
            );
        }
    }

    #[test]
    fn build_safe_cache_track_path_confines_to_cache_dir() {
        let cache_dir = PathBuf::from("/tmp/los-rodillos-test-cache");
        let track_id = Uuid::new_v4();

        let ok_path = build_safe_cache_track_path(&cache_dir, track_id, Some("FLAC"))
            .expect("extension FLAC valide");
        assert_eq!(ok_path.parent(), Some(cache_dir.as_path()));
        assert_eq!(
            ok_path.file_name().and_then(|n| n.to_str()),
            Some(format!("{track_id}.flac").as_str())
        );

        assert!(build_safe_cache_track_path(&cache_dir, track_id, None).is_err());
        assert!(build_safe_cache_track_path(&cache_dir, track_id, Some("../../etc/passwd")).is_err());
        assert!(validate_safe_cache_child(&cache_dir, "../escape.flac").is_err());
        assert!(validate_safe_cache_child(&cache_dir, "sub/file.flac").is_err());
        assert!(validate_safe_cache_child(&cache_dir, "/tmp/abs.flac").is_err());
    }

    #[test]
    fn blob_size_limit_accepts_up_to_250_mib_and_rejects_above() {
        assert!(ensure_blob_size_within_limit(0).is_ok());
        assert!(ensure_blob_size_within_limit(MAX_BLOB_SIZE_BYTES).is_ok());
        let err = ensure_blob_size_within_limit(MAX_BLOB_SIZE_BYTES + 1)
            .expect_err("blob > 250 Mo doit être rejeté");
        assert_eq!(err.to_string(), "Fichier trop volumineux.");
    }
}
