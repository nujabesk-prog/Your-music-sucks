//! P2P Manager — Couche réseau Iroh (`iroh`, `iroh-gossip`, `iroh-blobs`),
//! Mode Confidentiel IP (relais chiffré uniquement via `clear_ip_transports`),
//! tickets sans IP, distribution bit-exact et synchronisation horloge monotone.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, Mutex};

use anyhow::{anyhow, Context, Result};
use bytes::Bytes;
use iroh::endpoint::presets;
use iroh::protocol::Router;
use iroh::{Endpoint, EndpointId, RelayMode, SecretKey};
use iroh_blobs::store::fs::FsStore;
use iroh_blobs::{BlobsProtocol, Hash};
use iroh_gossip::{Gossip, GossipReceiver, GossipSender, TopicId};
use serde::{Deserialize, Serialize};
use tauri::async_runtime::JoinHandle;
use uuid::Uuid;

use crate::p2p_sync::{public_directory_topic_id, MonotonicClockSync, RoomTicket};
use crate::room::{GossipMessage, PeerId};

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

    builder
        .bind()
        .await
        .map_err(|e| anyhow!("Impossible de démarrer l'endpoint Iroh: {e}"))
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
    ) -> Result<(EndpointId, TopicId, String, GossipReceiver)> {
        self.shutdown().await;
        self.status = P2pStatus::Connecting;

        let endpoint = bind_iroh_endpoint(secret_key, privacy_relay_only).await?;
        let relay_url = endpoint
            .addr()
            .relay_urls()
            .next()
            .map(|u| u.to_string());

        let store_dir =
            std::env::temp_dir().join(format!("los-rodillos-blobs-{}", Uuid::new_v4()));
        let store = FsStore::load(&store_dir)
            .await
            .map_err(|e| anyhow!("Initialisation iroh-blobs FsStore échouée: {e}"))?;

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

        let topic = gossip
            .subscribe(topic_id, vec![])
            .await
            .map_err(|e| anyhow!("Souscription iroh-gossip hôte échouée: {e}"))?;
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
    ) -> Result<(EndpointId, RoomTicket, GossipReceiver)> {
        self.shutdown().await;
        self.status = P2pStatus::Connecting;

        let ticket = RoomTicket::decode(raw_ticket)?;
        let host_id = ticket.host_endpoint_id()?;
        let topic_id = ticket.topic_id();

        let endpoint = bind_iroh_endpoint(secret_key, privacy_relay_only).await?;

        let store_dir =
            std::env::temp_dir().join(format!("los-rodillos-blobs-{}", Uuid::new_v4()));
        let store = FsStore::load(&store_dir)
            .await
            .map_err(|e| anyhow!("Initialisation iroh-blobs FsStore échouée: {e}"))?;

        let gossip = Gossip::builder().spawn(endpoint.clone());
        let blobs = BlobsProtocol::new(&store, None);

        let router = Router::builder(endpoint.clone())
            .accept(iroh_gossip::ALPN, gossip.clone())
            .accept(iroh_blobs::ALPN, blobs)
            .spawn();

        let topic = gossip
            .subscribe(topic_id, vec![host_id])
            .await
            .map_err(|e| anyhow!("Souscription iroh-gossip invité échouée: {e}"))?;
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
            .ok_or_else(|| anyhow!("Aucune session Iroh active"))?;
        let topic = sess
            .gossip
            .subscribe(public_directory_topic_id(), vec![])
            .await
            .map_err(|e| anyhow!("Souscription annuaire public échouée: {e}"))?;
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
            .ok_or_else(|| anyhow!("Aucune session Iroh active"))?;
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

    /// Télécharge un blob bit-exact depuis les pairs fournisseurs et l'exporte vers `dest_path`.
    pub async fn download_blob_to_file(
        &self,
        hash_str: &str,
        providers: Vec<EndpointId>,
        dest_path: &Path,
    ) -> Result<PathBuf> {
        let sess = self
            .session
            .as_ref()
            .ok_or_else(|| anyhow!("Aucune session Iroh active"))?;
        let hash = Hash::from_str(hash_str)
            .map_err(|e| anyhow!("Hash BLAKE3 invalide ({hash_str}): {e}"))?;

        if let Some(parent) = dest_path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }

        let downloader = sess.store.downloader(&sess.endpoint);
        downloader
            .download(hash, providers)
            .await
            .map_err(|e| anyhow!("Téléchargement iroh-blobs échoué: {e}"))?;

        sess.store
            .blobs()
            .export(hash, dest_path)
            .await
            .map_err(|e| anyhow!("Export iroh-blobs vers disque échoué: {e}"))?;

        Ok(dest_path.to_path_buf())
    }

    /// Ferme proprement le routeur Iroh, les tâches de fond et le store temporaire.
    pub async fn shutdown(&mut self) {
        if let Some(sess) = self.session.take() {
            for task in sess.tasks {
                task.abort();
            }
            let _ = sess.router.shutdown().await;
            let _ = tokio::fs::remove_dir_all(&sess.store_dir).await;
        }
        self.status = P2pStatus::Disconnected;
    }
}
