//! Annuaire décentralisé des salons publics (`iroh-gossip` global, zéro VPS).
//!
//! - Côté Lobby : écoute le topic global `"los-rodillos-player-public-directory-v1"`,
//!   expire les salons inactifs après 30 secondes et émet `directory:rooms-updated`.
//! - Côté Hôte Public : diffuse toutes les 10 secondes un `PublicRoomAnnouncement`.

use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use futures_lite::StreamExt;
use iroh::protocol::Router;
use iroh_gossip::{Event, Gossip};
use tauri::async_runtime::JoinHandle;
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::Mutex;

use crate::commands::AppState;
use crate::p2p::bind_iroh_endpoint;
use crate::p2p_sync::{public_directory_topic_id, PublicDirectoryCache, PublicRoomAnnouncement};

pub const EVENT_DIRECTORY_ROOMS: &str = "directory:rooms-updated";

/// Gestionnaire de l'écouteur d'annuaire public dans le Lobby.
#[derive(Default)]
pub struct PublicDirectoryListener {
    cache: Arc<Mutex<PublicDirectoryCache>>,
    router: Option<Router>,
    tasks: Vec<JoinHandle<()>>,
}

impl PublicDirectoryListener {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn active_rooms(&self) -> Vec<PublicRoomAnnouncement> {
        let mut cache = self.cache.lock().await;
        cache.active_rooms(Instant::now())
    }

    /// Démarre l'écoute de l'annuaire public global si elle n'est pas déjà active.
    pub async fn start(
        &mut self,
        app: AppHandle,
        secret_key: iroh::SecretKey,
        privacy_relay_only: bool,
    ) -> anyhow::Result<()> {
        if self.router.is_some() {
            return Ok(());
        }

        let endpoint = bind_iroh_endpoint(secret_key, privacy_relay_only).await?;
        let gossip = Gossip::builder().spawn(endpoint.clone());
        let router = Router::builder(endpoint)
            .accept(iroh_gossip::ALPN, gossip.clone())
            .spawn();

        let topic = gossip
            .subscribe(public_directory_topic_id(), vec![])
            .await
            .map_err(|e| anyhow::anyhow!("Souscription annuaire public échouée: {e}"))?;
        let (_sender, mut receiver) = topic.split();

        let cache_recv = Arc::clone(&self.cache);
        let app_recv = app.clone();
        let recv_task = tauri::async_runtime::spawn(async move {
            while let Some(event_res) = receiver.next().await {
                if let Ok(Event::Received(msg)) = event_res {
                    if let Ok(ann) = serde_json::from_slice::<PublicRoomAnnouncement>(&msg.content)
                    {
                        let rooms = {
                            let mut c = cache_recv.lock().await;
                            c.upsert(ann, Instant::now());
                            c.active_rooms(Instant::now())
                        };
                        let _ = app_recv.emit(EVENT_DIRECTORY_ROOMS, rooms);
                    }
                }
            }
        });

        let cache_prune = Arc::clone(&self.cache);
        let app_prune = app;
        let prune_task = tauri::async_runtime::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(5));
            loop {
                interval.tick().await;
                let maybe_rooms = {
                    let mut c = cache_prune.lock().await;
                    if c.prune_expired(Instant::now()) {
                        Some(c.active_rooms(Instant::now()))
                    } else {
                        None
                    }
                };
                if let Some(rooms) = maybe_rooms {
                    let _ = app_prune.emit(EVENT_DIRECTORY_ROOMS, rooms);
                }
            }
        });

        self.router = Some(router);
        self.tasks = vec![recv_task, prune_task];
        Ok(())
    }

    pub async fn stop(&mut self) {
        for task in self.tasks.drain(..) {
            task.abort();
        }
        if let Some(router) = self.router.take() {
            let _ = router.shutdown().await;
        }
    }
}

/// Boucle côté hôte diffusant toutes les 10 secondes l'annonce du salon public sur l'annuaire global.
pub fn spawn_public_room_announcer(app: AppHandle) -> JoinHandle<()> {
    tauri::async_runtime::spawn(async move {
        let sender = {
            let state = app.state::<AppState>();
            let res = state.p2p.lock().await.subscribe_public_directory().await;
            res.ok()
        };
        let Some(sender) = sender else {
            return;
        };

        let mut interval = tokio::time::interval(Duration::from_secs(10));
        loop {
            interval.tick().await;
            let state = app.state::<AppState>();
            let announcement = {
                let room = state.room.lock().await;
                let rs = room.state();
                let ticket = state.ticket.lock().await.clone();
                let topic_id = state.p2p.lock().await.topic_id();

                if !rs.is_host || !rs.is_public {
                    None
                } else if let (Some(ticket), Some(tid)) = (ticket, topic_id) {
                    Some(PublicRoomAnnouncement {
                        room_id: tid.to_string(),
                        name: rs.room_name.clone(),
                        current_track_title: rs
                            .playback
                            .current_track
                            .as_ref()
                            .map(|t| format!("{} — {}", t.title, t.artist)),
                        peer_count: rs.peers.len(),
                        ticket,
                        host_id: rs.host_id.clone(),
                    })
                } else {
                    None
                }
            };

            let Some(ann) = announcement else {
                continue;
            };
            if let Ok(bytes) = serde_json::to_vec(&ann) {
                if let Err(err) = sender.broadcast(Bytes::from(bytes)).await {
                    tracing::debug!("Échec annonce salon public: {err}");
                }
            }
        }
    })
}
