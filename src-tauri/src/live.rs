//! Diffusion d'un direct : chaque auditeur se connecte à la personne en live, qui lui envoie les
//! blocs FLAC au fil de l'eau sur une connexion chiffrée.
//!
//! Hors d'un live, toute demande est refusée. Pendant un live, seuls les membres du salon
//! reçoivent le son : l'identité d'un pair est garantie par la connexion.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use anyhow::{anyhow, Result};
use bytes::Bytes;
use iroh::endpoint::{ConnectOptions, Connection, QuicTransportConfig, RecvStream, SendStream};
use iroh::protocol::{AcceptError, ProtocolHandler};
use iroh::{Endpoint, EndpointId};
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, Semaphore};
use uuid::Uuid;

use crate::live_codec::LiveFormat;

pub const LIVE_ALPN: &[u8] = b"your-music-sucks/live/1";

const MAX_REQUEST_BYTES: usize = 1024;
/// Un bloc de 20 ms sans aucune compression fait moins de 12 Ko.
const MAX_MESSAGE_BYTES: usize = 32 * 1024;
/// Blocs gardés pour un auditeur en retard : environ une seconde.
const BACKLOG_BLOCKS: usize = 50;
/// Son en route vers un auditeur, une seconde environ : au-delà, le retard s'accumulerait.
const RECEIVE_WINDOW_BYTES: u32 = 256 * 1024;
const MAX_LISTENERS: usize = 64;
const IO_TIMEOUT: Duration = Duration::from_secs(10);

pub type MembershipFuture = Pin<Box<dyn Future<Output = bool> + Send>>;
/// Dit si un pair est membre du salon au moment où il demande à écouter.
pub type Membership = Arc<dyn Fn(EndpointId) -> MembershipFuture + Send + Sync>;

/// Un bloc de 20 ms prêt à partir.
#[derive(Debug, Clone)]
pub struct LiveBlock {
    pub format: LiveFormat,
    pub full: Bytes,
    /// Version allégée, codée seulement si un auditeur en a besoin.
    pub light: Option<Bytes>,
}

struct OnAir {
    track_id: Uuid,
    is_member: Membership,
    blocks: broadcast::Sender<LiveBlock>,
}

#[derive(Serialize, Deserialize)]
struct ListenRequest {
    track_id: Uuid,
}

/// Émetteur de la session, inactif tant que [`LiveBroadcaster::open`] n'a pas été appelé.
#[derive(Clone)]
pub struct LiveBroadcaster {
    on_air: Arc<Mutex<Option<OnAir>>>,
    light_listeners: Arc<AtomicUsize>,
    slots: Arc<Semaphore>,
}

impl Default for LiveBroadcaster {
    fn default() -> Self {
        Self {
            on_air: Arc::default(),
            light_listeners: Arc::default(),
            slots: Arc::new(Semaphore::new(MAX_LISTENERS)),
        }
    }
}

impl std::fmt::Debug for LiveBroadcaster {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiveBroadcaster").finish_non_exhaustive()
    }
}

impl LiveBroadcaster {
    fn lock(&self) -> MutexGuard<'_, Option<OnAir>> {
        self.on_air.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ouvre le live aux membres du salon. Il se ferme quand le [`LiveSender`] est détruit.
    pub fn open(&self, track_id: Uuid, is_member: Membership) -> LiveSender {
        let (blocks, _) = broadcast::channel(BACKLOG_BLOCKS);
        *self.lock() = Some(OnAir {
            track_id,
            is_member,
            blocks: blocks.clone(),
        });
        LiveSender {
            broadcaster: self.clone(),
            track_id,
            blocks,
        }
    }

    async fn subscribe(&self, track_id: Uuid, peer: EndpointId) -> Option<broadcast::Receiver<LiveBlock>> {
        let (is_member, blocks) = {
            let on_air = self.lock();
            let live = on_air.as_ref().filter(|live| live.track_id == track_id)?;
            (Arc::clone(&live.is_member), live.blocks.subscribe())
        };
        is_member(peer).await.then_some(blocks)
    }

    async fn serve(&self, conn: &Connection) -> Result<()> {
        let _slot = self.slots.try_acquire()?;
        let (mut send, request) = tokio::time::timeout(IO_TIMEOUT, async {
            let (send, mut recv) = conn.accept_bi().await?;
            let raw = recv.read_to_end(MAX_REQUEST_BYTES).await?;
            Ok::<_, anyhow::Error>((send, serde_json::from_slice::<ListenRequest>(&raw)?))
        })
        .await??;
        let Some(mut blocks) = self.subscribe(request.track_id, conn.remote_id()).await else {
            conn.close(1u32.into(), b"refused");
            return Ok(());
        };

        let mut light: Option<LightListener> = None;
        let mut announced = None;
        loop {
            let block = tokio::select! {
                block = blocks.recv() => block,
                _ = conn.closed() => return Ok(()),
            };
            let block = match block {
                Ok(block) => block,
                Err(broadcast::error::RecvError::Lagged(lost)) => {
                    tracing::info!("Auditeur en retard : {lost} blocs sautés.");
                    light.get_or_insert_with(|| LightListener::new(&self.light_listeners));
                    continue;
                }
                Err(broadcast::error::RecvError::Closed) => break,
            };
            if announced != Some(block.format) {
                announced = Some(block.format);
                write_message(&mut send, FORMAT, &serde_json::to_vec(&block.format)?).await?;
            }
            let sound = match (&light, &block.light) {
                (Some(_), Some(light)) => light,
                _ => &block.full,
            };
            write_message(&mut send, SOUND, sound).await?;
        }
        send.finish()?;
        // L'auditeur ferme la connexion une fois tout lu.
        let _ = tokio::time::timeout(IO_TIMEOUT, conn.closed()).await;
        Ok(())
    }
}

impl ProtocolHandler for LiveBroadcaster {
    async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
        if let Err(err) = self.serve(&connection).await {
            tracing::debug!("Écoute du live interrompue : {err}");
        }
        Ok(())
    }
}

/// Compte un auditeur servi en version allégée tant qu'il est connecté.
struct LightListener(Arc<AtomicUsize>);

impl LightListener {
    fn new(count: &Arc<AtomicUsize>) -> Self {
        count.fetch_add(1, Ordering::Relaxed);
        Self(Arc::clone(count))
    }
}

impl Drop for LightListener {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Côté personne en live. Le détruire termine le live pour tous les auditeurs.
pub struct LiveSender {
    broadcaster: LiveBroadcaster,
    track_id: Uuid,
    blocks: broadcast::Sender<LiveBlock>,
}

impl LiveSender {
    pub fn has_listeners(&self) -> bool {
        self.blocks.receiver_count() > 0
    }

    pub fn needs_light(&self) -> bool {
        self.broadcaster.light_listeners.load(Ordering::Relaxed) > 0
    }

    pub fn send(&self, block: LiveBlock) {
        // Une erreur signifie seulement que personne n'écoute encore.
        let _ = self.blocks.send(block);
    }
}

impl Drop for LiveSender {
    fn drop(&mut self) {
        let mut on_air = self.broadcaster.lock();
        if on_air.as_ref().is_some_and(|live| live.track_id == self.track_id) {
            *on_air = None;
        }
    }
}

const FORMAT: u8 = 0;
const SOUND: u8 = 1;

/// Un message : sa taille sur 4 octets (type compris), son type, son contenu.
async fn write_message(send: &mut SendStream, kind: u8, content: &[u8]) -> Result<()> {
    let mut message = Vec::with_capacity(5 + content.len());
    message.extend((content.len() as u32 + 1).to_be_bytes());
    message.push(kind);
    message.extend(content);
    send.write_all(&message).await?;
    Ok(())
}

/// `None` quand la personne en live a terminé normalement.
async fn read_message(recv: &mut RecvStream) -> Result<Option<(u8, Vec<u8>)>> {
    let mut size = [0u8; 4];
    let Some(read) = recv.read(&mut size).await? else {
        return Ok(None);
    };
    recv.read_exact(&mut size[read..]).await?;
    let size = u32::from_be_bytes(size) as usize;
    if !(1..=MAX_MESSAGE_BYTES).contains(&size) {
        return Err(anyhow!("Taille de message invalide"));
    }
    let mut message = vec![0; size];
    recv.read_exact(&mut message).await?;
    let content = message.split_off(1);
    Ok(Some((message[0], content)))
}

/// Son reçu, dans l'ordre, pour le moteur audio.
#[derive(Debug, PartialEq)]
pub enum LivePacket {
    Format(LiveFormat),
    Sound(Vec<u8>),
}

/// Écoute le live `track_id` de `performer` jusqu'à sa fin (`Ok`) ou une coupure (`Err`).
///
/// `on_sound` est appelé à chaque bloc reçu. `first_sound` borne l'attente du premier.
pub async fn listen(
    endpoint: &Endpoint,
    performer: EndpointId,
    track_id: Uuid,
    first_sound: Duration,
    packets: &mpsc::SyncSender<LivePacket>,
    mut on_sound: impl FnMut(),
) -> Result<()> {
    let transport = QuicTransportConfig::builder()
        .stream_receive_window(RECEIVE_WINDOW_BYTES.into())
        .build();
    let options = ConnectOptions::new().with_transport_config(transport);
    let conn = tokio::time::timeout(IO_TIMEOUT, async {
        Ok::<_, anyhow::Error>(
            endpoint
                .connect_with_opts(performer, LIVE_ALPN, options)
                .await?
                .await?,
        )
    })
    .await??;
    let (mut send, mut recv) = conn.open_bi().await?;
    send.write_all(&serde_json::to_vec(&ListenRequest { track_id })?).await?;
    send.finish()?;

    let mut patience = first_sound;
    while let Some((kind, content)) = tokio::time::timeout(patience, read_message(&mut recv)).await?? {
        let packet = match kind {
            FORMAT => LivePacket::Format(
                serde_json::from_slice::<LiveFormat>(&content)
                    .ok()
                    .filter(|format| format.is_supported())
                    .ok_or_else(|| anyhow!("Format de live invalide"))?,
            ),
            SOUND => {
                patience = IO_TIMEOUT;
                on_sound();
                LivePacket::Sound(content)
            }
            _ => continue,
        };
        // File pleine : le moteur audio ne suit pas, mieux vaut perdre ce bloc que du retard.
        let _ = packets.try_send(packet);
    }
    conn.close(0u32.into(), b"done");
    Ok(())
}

#[cfg(test)]
#[path = "live_tests.rs"]
mod tests;
