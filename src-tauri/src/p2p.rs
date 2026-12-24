//! P2P Manager — Couche réseau Iroh (`iroh`, `iroh-gossip`, `iroh-blobs`),
//! Mode Confidentiel IP (relais chiffré uniquement via `clear_ip_transports`),
//! tickets sans IP, distribution bit-exact et synchronisation horloge monotone.

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use bytes::Bytes;
use futures_lite::{Stream, StreamExt};
use iroh::address_lookup::PkarrPublisher;
use iroh::endpoint::presets;
use iroh::protocol::Router;
use iroh::{Endpoint, EndpointId, RelayMode, SecretKey};
use iroh_blobs::api::blobs::BlobStatus;
use iroh_blobs::api::downloader::{DownloadProgressItem, Downloader};
use iroh_blobs::store::fs::options::Options as FsStoreOptions;
use iroh_blobs::store::fs::FsStore;
use iroh_blobs::store::{GcConfig, ProtectOutcome};
use iroh_blobs::util::connection_pool::Options as PoolOptions;
use iroh_blobs::{BlobsProtocol, Hash};
use iroh_gossip::{Gossip, GossipReceiver, GossipSender, TopicId};
use serde::{Deserialize, Serialize};
use tauri::async_runtime::JoinHandle;
use url::Url;
use uuid::Uuid;

use crate::audio_decode::verify_audio_content;
use crate::cover_art::{
    build_safe_cover_path, detect_cover_format, sanitize_cover_ext, MAX_COVER_SIZE_BYTES,
};
use crate::join_gate::{JOIN_ALPN, JoinGate, RoomSnapshot, request_join};
use crate::live::{LIVE_ALPN, LiveBroadcaster};
use crate::p2p_code::{DEFAULT_DIRECTORY, HostedRoom, OWN_ROOM_ERROR, RoomCode, RoomInvite};
use crate::incoming::{follow_arrival, Arrival, IncomingFile};
use crate::p2p_guards::MAX_GOSSIP_PAYLOAD_BYTES;
use crate::p2p_sync::{MonotonicClockSync, RoomTicket, public_directory_topic_id};
use crate::room::{GossipMessage, PeerId, RoomState};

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
    ledger: SharedLedger,
    pub store_dir: PathBuf,
    pub gossip_sender: GossipSender,
    /// Topic Gossip réel, secret partagé entre membres admis.
    pub topic_id: TopicId,
    /// Identifiant public du salon, celui qui figure dans le ticket.
    pub room_id: TopicId,
    pub host_endpoint_id: EndpointId,
    /// Invitation publiée par l'hôte, `None` chez un invité.
    invite: Option<HostInvite>,
    pub privacy_relay_only: bool,
    pub clock: Arc<Mutex<MonotonicClockSync>>,
    pub peer_rtts_ms: Arc<Mutex<HashMap<PeerId, u64>>>,
    pub tasks: Vec<JoinHandle<()>>,
}

struct HostInvite {
    ticket: String,
    /// Garde la fiche du ticket court dans l'annuaire tant que le salon est ouvert.
    _publisher: PkarrPublisher,
}

/// Paramètres d'ouverture d'un salon côté hôte.
pub struct HostOptions {
    /// Identifiant du salon à rouvrir, `None` pour un nouveau salon.
    pub room_id: Option<TopicId>,
    pub room_name: String,
    pub is_public: bool,
    pub password_hash: Option<String>,
    pub snapshot: RoomSnapshot,
}

/// Résultat d'une entrée acceptée par l'hôte.
pub struct JoinedRoom {
    pub local_id: EndpointId,
    pub ticket: RoomTicket,
    pub state: RoomState,
    pub receiver: GossipReceiver,
}

struct SessionIds {
    topic_id: TopicId,
    room_id: TopicId,
    host_id: EndpointId,
}

fn random_topic_id() -> TopicId {
    // 32 octets issus du générateur cryptographique du système, via la génération de clé Iroh.
    TopicId::from_bytes(SecretKey::generate().to_bytes())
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

/// Durée sans aucun octet reçu au-delà de laquelle un téléchargement est abandonné.
const TRANSFER_STALL_TIMEOUT: Duration = Duration::from_secs(15);

/// Attentes avant chaque nouvel essai d'un transfert coupé. Ce qui est déjà reçu est gardé.
const TRANSFER_RETRY_DELAYS: [Duration; 3] = [
    Duration::from_millis(500),
    Duration::from_secs(2),
    Duration::from_secs(5),
];

/// Prochain événement de téléchargement, ou une erreur si le transfert est bloqué.
async fn next_progress<S>(progress: &mut S) -> Result<Option<DownloadProgressItem>>
where
    S: Stream<Item = DownloadProgressItem> + Unpin,
{
    tokio::time::timeout(TRANSFER_STALL_TIMEOUT, progress.next())
        .await
        .map_err(|_| anyhow!("Téléchargement interrompu : aucune donnée reçue."))
}

/// Message affiché quand un fichier reçu n'est pas de l'audio malgré son extension.
pub const NOT_AUDIO_ERROR: &str = "Fichier reçu refusé et supprimé : ce n'est pas de l'audio.";

/// Fréquence d'effacement des blobs refusés ou libérés dans le stockage de session.
const BLOBS_SWEEP_INTERVAL: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 60 });

/// Blobs de la session : tout ce qui n'est pas dans `kept` est effacé périodiquement.
#[derive(Debug, Default)]
struct BlobLedger {
    kept: HashSet<Hash>,
    rejected: HashSet<Hash>,
}

type SharedLedger = Arc<Mutex<BlobLedger>>;

fn lock_ledger(ledger: &SharedLedger) -> std::sync::MutexGuard<'_, BlobLedger> {
    ledger
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Ouvre le stockage de session avec effacement périodique des blobs refusés ou libérés.
async fn open_session_store(store_dir: &Path, ledger: SharedLedger) -> Result<FsStore> {
    let mut options = FsStoreOptions::new(store_dir);
    options.gc = Some(GcConfig {
        interval: BLOBS_SWEEP_INTERVAL,
        add_protected: Some(Arc::new(move |live| {
            live.extend(lock_ledger(&ledger).kept.iter().copied());
            Box::pin(std::future::ready(ProtectOutcome::Continue))
        })),
    });
    FsStore::load_with_opts(store_dir.join("blobs.db"), options)
        .await
        .map_err(|e| anyhow!("{e}"))
}

/// Suit la réception d'un fichier, pour l'annoncer aux autres membres.
pub type ProgressSender = tokio::sync::watch::Sender<crate::room::DownloadProgress>;

/// Échec d'un essai de transfert.
enum FetchError {
    /// Coupure : un nouvel essai peut réussir.
    Interrupted(anyhow::Error),
    TooLarge(anyhow::Error),
}

/// Partage et téléchargement de fichiers via `iroh-blobs`, indépendants du verrou `P2pManager`.
#[derive(Debug, Clone)]
pub struct BlobTransfers {
    store: FsStore,
    endpoint: Endpoint,
    ledger: SharedLedger,
}

impl BlobTransfers {
    /// Protège `hash` de l'effacement périodique, sauf s'il a déjà été refusé.
    fn keep(&self, hash: Hash) -> Result<()> {
        let mut ledger = lock_ledger(&self.ledger);
        if ledger.rejected.contains(&hash) {
            return Err(anyhow!(NOT_AUDIO_ERROR));
        }
        ledger.kept.insert(hash);
        Ok(())
    }

    /// Refuse définitivement `hash` pour cette session et le laisse effacer du stockage.
    fn reject(&self, hash: Hash) {
        let mut ledger = lock_ledger(&self.ledger);
        ledger.kept.remove(&hash);
        ledger.rejected.insert(hash);
    }

    /// Laisse effacer un fichier du stockage de session, dans la minute qui suit.
    pub fn release(&self, hash_str: &str) {
        if let Ok(hash) = Hash::from_str(hash_str) {
            lock_ledger(&self.ledger).kept.remove(&hash);
        }
    }

    /// Ingère un fichier local dans `iroh-blobs` sans recompression (transfert bit-exact).
    pub async fn share_file(&self, path: &Path) -> Result<String> {
        let abs = std::fs::canonicalize(path)
            .with_context(|| format!("Chemin canonique introuvable pour {}", path.display()))?;
        let tag = self
            .store
            .blobs()
            .add_path(&abs)
            // Étiquette temporaire : c'est `kept` qui protège le fichier, pour pouvoir l'effacer.
            .temp_tag()
            .await
            .map_err(|e| anyhow!("Ajout iroh-blobs échoué: {e}"))?;
        lock_ledger(&self.ledger).kept.insert(tag.hash());
        Ok(tag.hash().to_string())
    }

    /// Prépare un transfert. `iroh-blobs` abandonne une connexion au bout d'une seconde, trop peu
    /// quand un relai chargé achemine encore le morceau précédent.
    fn new_downloader(&self) -> Downloader {
        let mut options = PoolOptions::default();
        options.connect_timeout = TRANSFER_STALL_TIMEOUT;
        Downloader::builder(&self.store, &self.endpoint)
            .pool_options(options)
            .build()
    }

    /// Reçoit `hash` dans le stockage de session, en reprenant ce qui s'y trouve déjà.
    async fn fetch_blob(
        &self,
        hash: Hash,
        providers: Vec<EndpointId>,
        progress: Option<&ProgressSender>,
    ) -> Result<(), FetchError> {
        let interrupted = |reason: String| FetchError::Interrupted(anyhow!(reason));
        // Un nouveau `downloader` à chaque essai : il ne réutilise pas une connexion morte.
        let mut events = self
            .new_downloader()
            .download(hash, providers)
            .stream()
            .await
            .map_err(|e| interrupted(e.to_string()))?;

        let mut total_bytes = 0;
        while let Some(item) = next_progress(&mut events)
            .await
            .map_err(FetchError::Interrupted)?
        {
            match item {
                DownloadProgressItem::Progress(received_bytes) => {
                    ensure_blob_size_within_limit(received_bytes).map_err(FetchError::TooLarge)?;
                    let Some(progress) = progress else {
                        continue;
                    };
                    if total_bytes == 0 {
                        // Taille annoncée par l'expéditeur, affichée mais jamais utilisée ailleurs.
                        total_bytes = self.store.blobs().observe(hash).await.map_or(0, |b| b.size());
                    }
                    progress.send_replace(crate::room::DownloadProgress {
                        received_bytes,
                        total_bytes,
                    });
                }
                DownloadProgressItem::Error(e) => return Err(interrupted(e.to_string())),
                DownloadProgressItem::DownloadError => {
                    return Err(interrupted("aucun membre n'a pu l'envoyer".to_string()));
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Lecture de `hash_str` pendant sa réception, suivie par [`Self::follow`].
    pub fn incoming_file(
        &self,
        hash_str: &str,
        file_ext: Option<&str>,
        arrival: tokio::sync::watch::Receiver<Arrival>,
    ) -> Option<IncomingFile> {
        let hash = Hash::from_str(hash_str).ok()?;
        let ext = sanitize_audio_ext(file_ext?).ok()?;
        IncomingFile::new(self.store.clone(), hash, ext, arrival)
    }

    /// Tient `arrival` à jour pendant la réception de `hash_str`.
    pub async fn follow(&self, hash_str: &str, arrival: &tokio::sync::watch::Sender<Arrival>) {
        if let Ok(hash) = Hash::from_str(hash_str) {
            follow_arrival(&self.store, hash, arrival).await;
        }
    }

    /// Télécharge un blob bit-exact depuis les pairs fournisseurs et l'exporte dans `cache_dir`
    /// après validation stricte de `file_ext`, confinement dans le dossier de cache et vérification
    /// que le contenu est réellement de l'audio.
    ///
    /// `progress` suit la réception, pour l'annoncer aux autres membres.
    pub async fn download_blob_to_file(
        &self,
        hash_str: &str,
        providers: Vec<EndpointId>,
        cache_dir: &Path,
        track_id: Uuid,
        file_ext: Option<&str>,
        progress: Option<&ProgressSender>,
    ) -> Result<PathBuf> {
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
        self.keep(hash)?;

        let mut delays = TRANSFER_RETRY_DELAYS.iter();
        while let Err(err) = self.fetch_blob(hash, providers.clone(), progress).await {
            let _ = tokio::fs::remove_file(&verified_dest).await;
            let delay = match err {
                FetchError::TooLarge(err) => return Err(err),
                FetchError::Interrupted(err) => {
                    tracing::warn!("Transfert interrompu ({hash_str}) : {err:#}");
                    delays.next().ok_or(err)?
                }
            };
            tokio::time::sleep(*delay).await;
        }

        // Vérification stricte de la taille du blob complet avant tout export sur disque.
        match self.store.blobs().status(hash).await {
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

        // Le fichier ne prend son nom définitif qu'une fois son contenu vérifié.
        let tmp_path =
            canonical_cache.join(format!(".{track_id}.{}.tmp", Uuid::new_v4().simple()));
        if let Err(e) = self.store.blobs().export(hash, &tmp_path).await {
            let _ = tokio::fs::remove_file(&tmp_path).await;
            tracing::error!("Export iroh-blobs vers disque échoué: {e}");
            return Err(anyhow!("Impossible d'enregistrer le fichier audio."));
        }

        let ext = sanitize_audio_ext(file_ext.unwrap_or_default())?;
        let checked_path = tmp_path.clone();
        // Un échec du thread (panique du décodeur) vaut refus.
        let verdict = tokio::task::spawn_blocking(move || verify_audio_content(&checked_path, ext))
            .await
            .unwrap_or_else(|e| Err(anyhow!("Analyse interrompue : {e}")));
        if let Err(err) = verdict {
            tracing::warn!("Fichier reçu refusé ({hash_str}): {err:#}");
            let _ = tokio::fs::remove_file(&tmp_path).await;
            self.reject(hash);
            return Err(anyhow!(NOT_AUDIO_ERROR));
        }

        if let Err(e) = tokio::fs::rename(&tmp_path, &verified_dest).await {
            let _ = tokio::fs::remove_file(&tmp_path).await;
            tracing::error!("Renommage du fichier audio échoué: {e}");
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
        self.keep(hash)?;

        let downloader = self.new_downloader();
        let mut progress = downloader
            .download(hash, providers)
            .stream()
            .await
            .map_err(|e| {
                tracing::debug!("Téléchargement pochette iroh-blobs échoué: {e}");
                anyhow!("Impossible de télécharger l'image.")
            })?;

        let max_bytes = MAX_COVER_SIZE_BYTES as u64;
        while let Some(item) = next_progress(&mut progress).await? {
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

        match self.store.blobs().status(hash).await {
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

        let tmp_path =
            canonical_covers.join(format!(".{track_id}.{}.tmp", Uuid::new_v4().simple()));
        if let Err(e) = self.store.blobs().export(hash, &tmp_path).await {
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
}

/// Gestionnaire P2P Iroh (`iroh` + `iroh-gossip` + `iroh-blobs`).
pub struct P2pManager {
    status: P2pStatus,
    session: Option<P2pSession>,
    live: LiveBroadcaster,
    /// Annuaire où sont publiées les fiches des tickets courts.
    directory: Url,
}

impl Default for P2pManager {
    fn default() -> Self {
        Self {
            status: P2pStatus::default(),
            session: None,
            live: LiveBroadcaster::default(),
            directory: DEFAULT_DIRECTORY.parse().expect("URL valide"),
        }
    }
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

    /// Identifiant public du salon (celui du ticket).
    pub fn room_id(&self) -> Option<TopicId> {
        self.session.as_ref().map(|s| s.room_id)
    }

    /// Ticket complet du salon hébergé ici, pour l'annuaire des salons publics.
    pub fn hosted_ticket(&self) -> Option<String> {
        let invite = self.session.as_ref()?.invite.as_ref()?;
        Some(invite.ticket.clone())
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

    /// Démarre un nœud Iroh en tant qu'hôte et retourne ses tickets.
    ///
    /// Un ticket mène à un identifiant public de salon, jamais le topic Gossip réel : celui-ci
    /// n'est remis qu'aux invités admis par la [`JoinGate`].
    pub async fn start_host(
        &mut self,
        secret_key: SecretKey,
        privacy_relay_only: bool,
        options: HostOptions,
        sessions_root_dir: &Path,
    ) -> Result<HostedRoom> {
        self.shutdown().await;
        self.status = P2pStatus::Connecting;
        let result = match bind_iroh_endpoint(secret_key, privacy_relay_only).await {
            Ok(endpoint) => {
                self.host_on(endpoint, privacy_relay_only, options, sessions_root_dir)
                    .await
            }
            Err(err) => Err(err),
        };
        if result.is_err() {
            self.status = P2pStatus::Disconnected;
        }
        result
    }

    async fn host_on(
        &mut self,
        endpoint: Endpoint,
        privacy_relay_only: bool,
        options: HostOptions,
        sessions_root_dir: &Path,
    ) -> Result<HostedRoom> {
        let host_id = endpoint.id();
        let relay_url = endpoint.addr().relay_urls().next().map(|u| u.to_string());
        let room_id = options.room_id.unwrap_or_else(random_topic_id);
        let topic_id = random_topic_id();
        // Le ticket ne contient JAMAIS d'adresse IP directe ni le topic réel.
        let ticket = RoomTicket::with_options(
            room_id,
            host_id,
            options.room_name,
            options.is_public,
            options.password_hash.is_some(),
            relay_url,
        )
        .encode()?;

        let code = RoomCode::for_room(host_id, room_id).await?;
        let publisher = code.publish(&endpoint, &self.directory, room_id).await?;

        let gate = JoinGate::new(
            room_id,
            options.is_public,
            topic_id,
            options.password_hash,
            options.snapshot,
        );
        let receiver = self
            .open_session(
                endpoint,
                SessionIds {
                    topic_id,
                    room_id,
                    host_id,
                },
                privacy_relay_only,
                Some(gate),
                sessions_root_dir,
            )
            .await?;
        if let Some(ref mut sess) = self.session {
            sess.invite = Some(HostInvite {
                ticket: ticket.clone(),
                _publisher: publisher,
            });
        }
        self.status = if privacy_relay_only {
            P2pStatus::ConnectedRelay
        } else {
            P2pStatus::ConnectedDirect
        };
        Ok(HostedRoom {
            host_id,
            room_id,
            code,
            ticket,
            receiver,
        })
    }

    /// Rejoint un salon à partir d'une invitation : l'hôte vérifie le mot de passe
    /// avant de remettre le topic du salon et son état complet.
    pub async fn join_with_invite(
        &mut self,
        invite: RoomInvite,
        secret_key: SecretKey,
        privacy_relay_only: bool,
        password: Option<String>,
        sessions_root_dir: &Path,
    ) -> Result<JoinedRoom> {
        self.shutdown().await;
        self.status = P2pStatus::Connecting;
        let result = match bind_iroh_endpoint(secret_key, privacy_relay_only).await {
            Ok(endpoint) => {
                self.join_on(
                    endpoint,
                    invite,
                    privacy_relay_only,
                    password,
                    sessions_root_dir,
                )
                .await
            }
            Err(err) => Err(err),
        };
        if result.is_err() {
            self.status = P2pStatus::Disconnected;
        }
        result
    }

    async fn join_on(
        &mut self,
        endpoint: Endpoint,
        invite: RoomInvite,
        privacy_relay_only: bool,
        password: Option<String>,
        sessions_root_dir: &Path,
    ) -> Result<JoinedRoom> {
        let local_id = endpoint.id();
        let admitted = Self::request_entry(&endpoint, invite, &self.directory, password).await;
        let (ticket, topic_id, state) = match admitted {
            Ok(admitted) => admitted,
            Err(err) => {
                endpoint.close().await;
                return Err(err);
            }
        };
        let host_id = ticket.host_endpoint_id()?;
        let receiver = self
            .open_session(
                endpoint,
                SessionIds {
                    topic_id,
                    room_id: ticket.topic_id(),
                    host_id,
                },
                privacy_relay_only,
                None,
                sessions_root_dir,
            )
            .await?;
        self.status = P2pStatus::ConnectedRelay;
        Ok(JoinedRoom {
            local_id,
            ticket,
            state,
            receiver,
        })
    }

    /// Trouve l'hôte puis lui demande l'entrée. Retourne le ticket complet du salon.
    async fn request_entry(
        endpoint: &Endpoint,
        invite: RoomInvite,
        directory: &Url,
        password: Option<String>,
    ) -> Result<(RoomTicket, TopicId, RoomState)> {
        match invite {
            RoomInvite::Ticket(ticket) => {
                let host_id = ticket.host_endpoint_id()?;
                let (topic_id, state) = request_join(endpoint, host_id, Some(ticket.topic_id()), password).await?;
                Ok((ticket, topic_id, state))
            }
            RoomInvite::Code(code) => {
                let (host_id, room_id) = code.resolve(endpoint, directory).await?;
                if host_id == endpoint.id() {
                    return Err(anyhow!(OWN_ROOM_ERROR));
                }
                let (topic_id, state) = request_join(endpoint, host_id, Some(room_id), password).await?;
                let ticket = RoomTicket::with_options(
                    room_id,
                    host_id,
                    state.room_name.clone(),
                    state.is_public,
                    state.requires_password,
                    None,
                );
                Ok((ticket, topic_id, state))
            }
        }
    }

    /// Ouvre le stockage, les protocoles et l'abonnement Gossip d'une session (hôte ou invité).
    async fn open_session(
        &mut self,
        endpoint: Endpoint,
        ids: SessionIds,
        privacy_relay_only: bool,
        gate: Option<JoinGate>,
        sessions_root_dir: &Path,
    ) -> Result<GossipReceiver> {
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
        let ledger = SharedLedger::default();
        let store = open_session_store(&store_dir, ledger.clone()).await.map_err(|e| {
            tracing::error!("Initialisation iroh-blobs FsStore échouée: {e}");
            anyhow!("Impossible d'ouvrir le stockage local.")
        })?;

        // La limite par défaut (4 Ko) ne laissait passer l'état du salon que jusqu'à ~5 morceaux.
        let gossip = Gossip::builder()
            .max_message_size(MAX_GOSSIP_PAYLOAD_BYTES)
            .spawn(endpoint.clone());
        let blobs = BlobsProtocol::new(&store, None);

        let mut router = Router::builder(endpoint.clone())
            .accept(iroh_gossip::ALPN, gossip.clone())
            .accept(iroh_blobs::ALPN, blobs)
            .accept(LIVE_ALPN, self.live.clone());
        if let Some(gate) = gate {
            router = router.accept(JOIN_ALPN, gate);
        }
        let router = router.spawn();

        let bootstrap = if ids.host_id == endpoint.id() {
            vec![]
        } else {
            vec![ids.host_id]
        };
        let topic = match gossip.subscribe(ids.topic_id, bootstrap).await {
            Ok(t) => t,
            Err(e) => {
                let _ = router.shutdown().await;
                drop(store);
                let _ = tokio::fs::remove_dir_all(&store_dir).await;
                tracing::error!("Souscription iroh-gossip échouée: {e}");
                return Err(anyhow!("Impossible de rejoindre les échanges du salon."));
            }
        };
        let (gossip_sender, gossip_receiver) = topic.split();

        self.session = Some(P2pSession {
            endpoint,
            router,
            gossip,
            store,
            ledger,
            store_dir,
            gossip_sender,
            topic_id: ids.topic_id,
            room_id: ids.room_id,
            host_endpoint_id: ids.host_id,
            invite: None,
            privacy_relay_only,
            clock: Arc::new(Mutex::new(MonotonicClockSync::new())),
            peer_rtts_ms: Arc::new(Mutex::new(HashMap::new())),
            tasks: Vec::new(),
        });
        Ok(gossip_receiver)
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

    /// Accès aux transferts de fichiers, utilisable **sans** garder le verrou `P2pManager` :
    /// un téléchargement peut durer des minutes et ne doit bloquer ni le chat ni la synchro.
    pub fn transfers(&self) -> Option<BlobTransfers> {
        self.session.as_ref().map(|s| BlobTransfers {
            store: s.store.clone(),
            endpoint: s.endpoint.clone(),
            ledger: s.ledger.clone(),
        })
    }

    /// De quoi écouter ou diffuser un live, sans garder le verrou `P2pManager`.
    pub fn live_session(&self) -> Option<(Endpoint, LiveBroadcaster)> {
        let endpoint = self.session.as_ref()?.endpoint.clone();
        Some((endpoint, self.live.clone()))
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

#[cfg(test)]
#[path = "p2p_network_tests.rs"]
mod network_tests;
