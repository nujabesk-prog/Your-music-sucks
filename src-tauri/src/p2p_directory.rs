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
/// Taille maximale autorisée d'un payload brut d'annonce annuaire public (8 Ko).
pub const MAX_DIRECTORY_PAYLOAD_BYTES: usize = 8 * 1024;

/// Vérifie la taille d'un payload d'annonce annuaire **avant** désérialisation JSON.
pub fn decode_directory_payload(payload: &[u8]) -> Result<PublicRoomAnnouncement, &'static str> {
    if payload.len() > MAX_DIRECTORY_PAYLOAD_BYTES {
        return Err("Payload annuaire public trop volumineux");
    }
    serde_json::from_slice::<PublicRoomAnnouncement>(payload)
        .map_err(|_| "Annonce annuaire public invalide")
}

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
            .map_err(|e| {
                tracing::error!("Souscription annuaire public échouée: {e}");
                anyhow::anyhow!("Impossible de charger la liste des salons publics.")
            })?;
        let (_sender, mut receiver) = topic.split();

        let cache_recv = Arc::clone(&self.cache);
        let app_recv = app.clone();
        let recv_task = tauri::async_runtime::spawn(async move {
            while let Some(event_res) = receiver.next().await {
                if let Ok(Event::Received(msg)) = event_res {
                    match decode_directory_payload(&msg.content) {
                        Ok(ann) => {
                            let maybe_rooms = {
                                let mut c = cache_recv.lock().await;
                                if c.upsert(ann, Instant::now()) {
                                    Some(c.active_rooms(Instant::now()))
                                } else {
                                    None
                                }
                            };
                            if let Some(rooms) = maybe_rooms {
                                let _ = app_recv.emit(EVENT_DIRECTORY_ROOMS, rooms);
                            }
                        }
                        Err(reason) => {
                            tracing::debug!("Message annuaire public ignoré: {reason}");
                        }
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
                // Verrous pris l'un après l'autre, jamais imbriqués (risque d'interblocage).
                let (ticket, room_id) = {
                    let p2p = state.p2p.lock().await;
                    (p2p.hosted_ticket(), p2p.room_id())
                };
                let room = state.room.lock().await;
                let rs = room.state();

                if !rs.is_host || !rs.is_public {
                    None
                } else if let (Some(ticket), Some(tid)) = (ticket, room_id) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directory_payload_above_limit_is_rejected_before_json_parsing() {
        let oversized = vec![b' '; MAX_DIRECTORY_PAYLOAD_BYTES + 1];
        assert_eq!(
            decode_directory_payload(&oversized),
            Err("Payload annuaire public trop volumineux")
        );

        let valid = PublicRoomAnnouncement {
            room_id: "room-1".to_string(),
            name: "Club Vinyl".to_string(),
            current_track_title: Some("Track — Artist".to_string()),
            peer_count: 4,
            ticket: "vinyl1:abcd".to_string(),
            host_id: "host-1".to_string(),
        };
        let bytes = serde_json::to_vec(&valid).expect("serialize announcement");
        assert!(bytes.len() <= MAX_DIRECTORY_PAYLOAD_BYTES);
        assert_eq!(decode_directory_payload(&bytes), Ok(valid));
    }
}
