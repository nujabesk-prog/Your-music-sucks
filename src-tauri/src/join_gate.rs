//! Porte d'entrée du salon : vérification du mot de passe **avant** tout accès.
//!
//! Le ticket ne donne que l'identité de l'hôte. L'invité ouvre une connexion directe, chiffrée
//! et authentifiée par la clé de l'hôte, puis présente le mot de passe. L'hôte ne révèle le topic
//! `iroh-gossip` du salon (secret, tiré au hasard à chaque ouverture) qu'après vérification.
//! Sans ce topic, impossible de lire les messages, donc de connaître l'empreinte des fichiers.
//! Le mot de passe n'est jamais diffusé aux autres membres.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use iroh::endpoint::Connection;
use iroh::protocol::{AcceptError, ProtocolHandler};
use iroh::{Endpoint, EndpointId};
use iroh_gossip::TopicId;
use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;

use crate::room::{RoomState, verify_room_password};

pub const JOIN_ALPN: &[u8] = b"los-rodillos/join/1";

const MAX_REQUEST_BYTES: usize = 4 * 1024;
const MAX_RESPONSE_BYTES: usize = 1024 * 1024;
/// Délai accordé à un pair pour envoyer sa demande, puis pour lire la réponse.
const PEER_IO_TIMEOUT: Duration = Duration::from_secs(10);
/// Attente maximale de son tour quand plusieurs mots de passe sont en cours de vérification.
const VERIFY_QUEUE_TIMEOUT: Duration = Duration::from_secs(8);
/// Pause imposée après chaque échec, tous pairs confondus (changer d'identité ne l'évite pas).
const FAILURE_PENALTY: Duration = Duration::from_millis(750);
const MAX_FAILURES_PER_PEER: usize = 5;
const FAILURE_WINDOW: Duration = Duration::from_secs(60);
const MAX_TRACKED_PEERS: usize = 1024;
/// Délai maximal de l'échange complet côté invité.
const JOIN_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Serialize, Deserialize)]
struct JoinRequest {
    /// Salon désigné par le ticket. La version 0.2.0 ne l'envoie pas.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    room: Option<TopicId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    password: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum JoinResponse {
    Accepted {
        topic: TopicId,
        state: Box<RoomState>,
    },
    Rejected {
        reason: String,
    },
}

pub type SnapshotFuture = Pin<Box<dyn Future<Output = RoomState> + Send>>;
/// Fournit l'état courant du salon au moment où un invité est admis.
pub type RoomSnapshot = Arc<dyn Fn() -> SnapshotFuture + Send + Sync>;

struct GateInner {
    room_id: TopicId,
    is_public: bool,
    topic: TopicId,
    password_hash: Option<String>,
    snapshot: RoomSnapshot,
    verify_slot: Semaphore,
    failures: Mutex<HashMap<EndpointId, Vec<Instant>>>,
}

/// Gestionnaire du protocole d'entrée, actif uniquement chez l'hôte.
#[derive(Clone)]
pub struct JoinGate {
    inner: Arc<GateInner>,
}

impl std::fmt::Debug for JoinGate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JoinGate").finish_non_exhaustive()
    }
}

impl JoinGate {
    pub fn new(
        room_id: TopicId,
        is_public: bool,
        topic: TopicId,
        password_hash: Option<String>,
        snapshot: RoomSnapshot,
    ) -> Self {
        Self {
            inner: Arc::new(GateInner {
                room_id,
                is_public,
                topic,
                password_hash,
                snapshot,
                verify_slot: Semaphore::new(1),
                failures: Mutex::new(HashMap::new()),
            }),
        }
    }

    fn too_many_failures(&self, peer: EndpointId) -> bool {
        let Ok(mut failures) = self.inner.failures.lock() else {
            return true;
        };
        failures.retain(|_, times| {
            times.retain(|t| t.elapsed() < FAILURE_WINDOW);
            !times.is_empty()
        });
        failures
            .get(&peer)
            .is_some_and(|times| times.len() >= MAX_FAILURES_PER_PEER)
    }

    fn record_failure(&self, peer: EndpointId) {
        if let Ok(mut failures) = self.inner.failures.lock() {
            if failures.len() < MAX_TRACKED_PEERS || failures.contains_key(&peer) {
                failures.entry(peer).or_default().push(Instant::now());
            }
        }
    }

    /// Un ticket n'ouvre que son salon, pas les autres salons du même hôte.
    fn check_room(&self, requested: Option<TopicId>) -> Result<(), &'static str> {
        match requested {
            Some(room) if room == self.inner.room_id => Ok(()),
            Some(_) => Err("Ce ticket est celui d'un autre salon de cet hôte."),
            // Invité en 0.2.0 : rien d'autre ne protège un salon privé sans mot de passe.
            None if !self.inner.is_public && self.inner.password_hash.is_none() => {
                Err("Mettez l'app à jour pour entrer dans ce salon.")
            }
            None => Ok(()),
        }
    }

    /// Vérifie le mot de passe. Un seul calcul Argon2 à la fois protège la machine de l'hôte.
    async fn check_password(
        &self,
        peer: EndpointId,
        candidate: Option<String>,
    ) -> Result<(), &'static str> {
        let Some(expected) = self.inner.password_hash.clone() else {
            return Ok(());
        };
        let Some(candidate) = candidate.filter(|p| !p.is_empty()) else {
            return Err("Ce salon est protégé par un mot de passe.");
        };
        let _slot = tokio::time::timeout(VERIFY_QUEUE_TIMEOUT, self.inner.verify_slot.acquire())
            .await
            .map_err(|_| "Salon occupé, réessayez dans un instant.")?
            .map_err(|_| "Salon fermé.")?;
        if self.too_many_failures(peer) {
            return Err("Trop d'essais, réessayez dans une minute.");
        }
        let valid =
            tokio::task::spawn_blocking(move || verify_room_password(&expected, &candidate))
                .await
                .unwrap_or(false);
        if valid {
            return Ok(());
        }
        self.record_failure(peer);
        tokio::time::sleep(FAILURE_PENALTY).await;
        Err("Mot de passe incorrect.")
    }

    async fn handle(&self, conn: &Connection) -> Result<()> {
        let peer = conn.remote_id();
        let (mut send, request) = tokio::time::timeout(PEER_IO_TIMEOUT, async {
            let (send, mut recv) = conn.accept_bi().await?;
            let raw = recv.read_to_end(MAX_REQUEST_BYTES).await?;
            Ok::<_, anyhow::Error>((send, serde_json::from_slice::<JoinRequest>(&raw)?))
        })
        .await??;

        let checked = match self.check_room(request.room) {
            Ok(()) => self.check_password(peer, request.password).await,
            Err(reason) => Err(reason),
        };
        let response = match checked {
            Ok(()) => {
                let state = (self.inner.snapshot)().await;
                if state.is_host {
                    JoinResponse::Accepted {
                        topic: self.inner.topic,
                        state: Box::new(state),
                    }
                } else {
                    JoinResponse::Rejected {
                        reason: "Le salon n'est pas encore prêt, réessayez.".to_string(),
                    }
                }
            }
            Err(reason) => {
                tracing::info!("Entrée refusée pour {peer} : {reason}");
                JoinResponse::Rejected {
                    reason: reason.to_string(),
                }
            }
        };
        send.write_all(&serde_json::to_vec(&response)?).await?;
        send.finish()?;
        // L'invité ferme la connexion une fois la réponse lue.
        let _ = tokio::time::timeout(PEER_IO_TIMEOUT, conn.closed()).await;
        Ok(())
    }
}

impl ProtocolHandler for JoinGate {
    async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
        if let Err(err) = self.handle(&connection).await {
            tracing::debug!("Demande d'entrée invalide : {err}");
        }
        Ok(())
    }
}

/// Demande l'entrée à l'hôte. Retourne le topic secret et l'état complet du salon.
pub async fn request_join(
    endpoint: &Endpoint,
    host_id: EndpointId,
    room: Option<TopicId>,
    password: Option<String>,
) -> Result<(TopicId, RoomState)> {
    let exchange = async {
        let conn = endpoint.connect(host_id, JOIN_ALPN).await?;
        let (mut send, mut recv) = conn.open_bi().await?;
        send.write_all(&serde_json::to_vec(&JoinRequest { room, password })?)
            .await?;
        send.finish()?;
        let raw = recv.read_to_end(MAX_RESPONSE_BYTES).await?;
        conn.close(0u32.into(), b"done");
        Ok::<_, anyhow::Error>(serde_json::from_slice::<JoinResponse>(&raw)?)
    };
    let response = tokio::time::timeout(JOIN_TIMEOUT, exchange)
        .await
        .map_err(|_| anyhow!("L'hôte du salon ne répond pas."))?
        .map_err(|e| {
            tracing::warn!("Demande d'entrée échouée: {e:#}");
            anyhow!("Impossible de joindre l'hôte du salon.")
        })?;
    match response {
        JoinResponse::Accepted { topic, state } => Ok((topic, *state)),
        JoinResponse::Rejected { reason } => {
            Err(anyhow!(reason.chars().take(200).collect::<String>()))
        }
    }
}
