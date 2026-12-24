//! Lecture d'un morceau pendant sa réception.
//!
//! `iroh-blobs` vérifie chaque bloc reçu par rapport à l'empreinte du fichier : le décodeur lit
//! donc exactement les octets d'origine, sans attendre la fin du transfert.

use std::collections::VecDeque;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures_lite::StreamExt;
use iroh_blobs::store::fs::FsStore;
use iroh_blobs::Hash;
use symphonia::core::io::MediaSource;
use tokio::runtime::Handle;
use tokio::sync::watch;

/// Formats lisibles depuis le début du fichier. Les autres attendent la fin du transfert.
const PLAYABLE_EARLY: &[&str] = &["flac", "wav", "aiff", "aif", "mp3", "m4a"];
/// Son d'avance exigé avant de commencer à jouer.
const HEAD_START_MS: u64 = 5_000;
/// Mesure minimale du débit avant de s'y fier.
const MIN_PACE_WINDOW: Duration = Duration::from_secs(1);
/// Durée sur laquelle le débit récent est mesuré.
const PACE_WINDOW: Duration = Duration::from_secs(4);
/// Rythme auquel une lecture en attente vérifie qu'elle est toujours utile.
const CANCEL_CHECK: Duration = Duration::from_millis(50);
/// Taille d'un bloc `iroh-blobs`.
const CHUNK_BYTES: u64 = 1024;

/// Partie d'un fichier déjà reçue, sans trou depuis le début.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Arrival {
    pub available: u64,
    /// 0 tant que la taille n'est pas connue.
    pub size: u64,
    /// Le transfert est abandonné : rien d'autre n'arrivera.
    pub failed: bool,
}

impl Arrival {
    pub fn is_complete(&self) -> bool {
        self.size > 0 && self.available >= self.size
    }
}

/// Tient `arrival` à jour pendant la réception de `hash`. Se termine quand tout est reçu.
pub async fn follow_arrival(store: &FsStore, hash: Hash, arrival: &watch::Sender<Arrival>) {
    let Ok(updates) = store.blobs().observe(hash).stream().await else {
        return;
    };
    let mut updates = Box::pin(updates);
    let mut received = iroh_blobs::api::proto::Bitfield::empty();
    while let Some(update) = updates.next().await {
        received.update(&update);
        let size = received.size();
        let available = match received.ranges.boundaries() {
            [start, end, ..] if start.0 == 0 => (end.0 * CHUNK_BYTES).min(size),
            [start] if start.0 == 0 => size,
            _ => 0,
        };
        arrival.send_if_modified(|current| {
            let changed = current.available != available || current.size != size;
            current.available = available;
            current.size = size;
            changed
        });
        if received.is_complete() {
            return;
        }
    }
}

/// Fichier en cours de réception, que le moteur audio peut ouvrir et rouvrir.
#[derive(Clone)]
pub struct IncomingFile {
    store: FsStore,
    hash: Hash,
    ext: String,
    arrival: watch::Receiver<Arrival>,
    runtime: Handle,
    /// Position du premier son dans le fichier, après les étiquettes et la pochette.
    audio_start: Arc<AtomicU64>,
}

impl IncomingFile {
    /// `None` si ce format ne se lit pas avant d'être complet.
    pub fn new(
        store: FsStore,
        hash: Hash,
        ext: &str,
        arrival: watch::Receiver<Arrival>,
    ) -> Option<Self> {
        let ext = ext.to_ascii_lowercase();
        PLAYABLE_EARLY.contains(&ext.as_str()).then(|| Self {
            store,
            hash,
            ext,
            arrival,
            runtime: Handle::current(),
            audio_start: Arc::default(),
        })
    }

    pub fn ext(&self) -> &str {
        &self.ext
    }

    pub fn arrival(&self) -> Arrival {
        *self.arrival.borrow()
    }

    /// Ouvre le fichier pour le décodeur. Une lecture en attente s'arrête quand `stop` passe à vrai.
    pub fn open(&self, stop: Arc<AtomicBool>) -> IncomingReader {
        IncomingReader {
            file: self.clone(),
            position: 0,
            seekable: Arc::new(AtomicBool::new(false)),
            stop,
        }
    }

    /// Vrai si la lecture peut partir de `position_ms` sans rattraper le transfert avant la fin.
    pub fn has_head_start(&self, pace: &mut Pace, duration_ms: u64, position_ms: u64) -> bool {
        let arrival = self.arrival();
        pace.note(Instant::now(), arrival.available);
        let start = self.audio_start.load(Ordering::Relaxed);
        has_head_start(arrival, start, pace.bytes_per_sec(), duration_ms, position_ms)
    }
}

fn has_head_start(
    arrival: Arrival,
    audio_start: u64,
    bytes_per_sec: Option<u64>,
    duration_ms: u64,
    position_ms: u64,
) -> bool {
    if arrival.is_complete() {
        return true;
    }
    let audio_bytes = arrival.size.saturating_sub(audio_start);
    if audio_bytes == 0 || duration_ms == 0 || position_ms >= duration_ms {
        return false;
    }
    let received = arrival.available.saturating_sub(audio_start);
    // u128 : une durée annoncée par un pair peut être aberrante.
    let received_ms = u128::from(received) * u128::from(duration_ms) / u128::from(audio_bytes);
    if received_ms < u128::from(position_ms) + u128::from(HEAD_START_MS) {
        return false;
    }
    let Some(speed) = bytes_per_sec.filter(|speed| *speed > 0) else {
        return false;
    };
    // Un quart de marge : le débit d'un relais varie.
    let missing_ms = u128::from(arrival.size - arrival.available) * 1_250 / u128::from(speed);
    missing_ms <= u128::from(duration_ms - position_ms)
}

/// Débit récent d'une réception.
#[derive(Debug, Default)]
pub struct Pace {
    samples: VecDeque<(Instant, u64)>,
}

impl Pace {
    fn note(&mut self, now: Instant, received: u64) {
        self.samples.push_back((now, received));
        while self.samples.get(1).is_some_and(|(at, _)| now - *at >= PACE_WINDOW) {
            self.samples.pop_front();
        }
    }

    fn bytes_per_sec(&self) -> Option<u64> {
        let (first, last) = (self.samples.front()?, self.samples.back()?);
        let elapsed = last.0 - first.0;
        if elapsed < MIN_PACE_WINDOW {
            return None;
        }
        let bytes = last.1.saturating_sub(first.1);
        Some((bytes as f64 / elapsed.as_secs_f64()) as u64)
    }
}

/// Vue du fichier donnée au décodeur : attend les octets qui ne sont pas encore là.
/// À n'utiliser que hors du runtime asynchrone (fil de décodage, `spawn_blocking`).
pub struct IncomingReader {
    file: IncomingFile,
    position: u64,
    seekable: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
}

impl IncomingReader {
    /// À passer à vrai une fois l'en-tête lu. Avant, `symphonia` parcourrait tout le fichier.
    pub fn seekable(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.seekable)
    }

    /// Attend au moins un octet à la position courante. 0 : fin du fichier.
    fn wait_available(&mut self) -> io::Result<u64> {
        loop {
            if self.stop.load(Ordering::Relaxed) {
                return Err(io::Error::other("lecture arrêtée"));
            }
            let arrival = *self.file.arrival.borrow_and_update();
            if arrival.available > self.position {
                return Ok(arrival.available - self.position);
            }
            if arrival.size > 0 && self.position >= arrival.size {
                return Ok(0);
            }
            if arrival.failed {
                return Err(io::Error::other("transfert interrompu"));
            }
            let changed = self.file.arrival.changed();
            let woken = self
                .file
                .runtime
                .block_on(async { tokio::time::timeout(CANCEL_CHECK, changed).await });
            if let Ok(Err(_)) = woken {
                return Err(io::Error::other("transfert interrompu"));
            }
        }
    }
}

impl Read for IncomingReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let len = self.wait_available()?.min(buf.len() as u64);
        if len == 0 {
            return Ok(0);
        }
        let range = self.position..self.position + len;
        let export = self.file.store.blobs().export_ranges(self.file.hash, range);
        let data = self
            .file
            .runtime
            .block_on(export.concatenate())
            .map_err(io::Error::other)?;
        let read = data.len().min(buf.len());
        buf[..read].copy_from_slice(&data[..read]);
        self.position += read as u64;
        if !self.is_seekable() {
            // L'en-tête se lit d'une traite : la dernière position lue précède le premier son.
            self.file.audio_start.store(self.position, Ordering::Relaxed);
        }
        Ok(read)
    }
}

impl Seek for IncomingReader {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let target = match to {
            SeekFrom::Start(position) => Some(position),
            SeekFrom::Current(delta) => self.position.checked_add_signed(delta),
            SeekFrom::End(delta) => self.file.arrival().size.checked_add_signed(delta),
        };
        self.position = target.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.position)
    }
}

impl MediaSource for IncomingReader {
    fn is_seekable(&self) -> bool {
        self.seekable.load(Ordering::Relaxed)
    }

    /// Ce qui est déjà là : une recherche dans le fichier ne doit pas viser plus loin.
    fn byte_len(&self) -> Option<u64> {
        Some(self.file.arrival().available)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1_000_000;

    fn received(available: u64, size: u64) -> Arrival {
        Arrival {
            available,
            size,
            failed: false,
        }
    }

    #[test]
    fn head_start_needs_a_few_seconds_and_a_fast_enough_transfer() {
        // 4 minutes, 24 Mo : 100 ko par seconde de son.
        let ready = |available, speed, position| {
            has_head_start(received(available, 24 * MB), 0, speed, 240_000, position)
        };
        assert!(ready(MB, Some(200_000), 0));
        assert!(!ready(400_000, Some(200_000), 0), "moins de 5 secondes d'avance");
        assert!(!ready(MB, Some(90_000), 0), "transfert plus lent que la musique");
        assert!(!ready(MB, None, 0), "débit inconnu");
        assert!(ready(18 * MB, Some(90_000), 0), "assez d'avance pour finir à temps");
        assert!(!ready(MB, Some(200_000), 60_000), "salon déjà plus loin");
        assert!(ready(7 * MB, Some(200_000), 60_000));
        assert!(ready(24 * MB, None, 60_000), "tout est reçu");
    }

    #[test]
    fn head_start_ignores_the_embedded_cover_and_unknown_sizes() {
        let arrival = received(3 * MB, 27 * MB);
        assert!(!has_head_start(arrival, 3 * MB, Some(MB), 240_000, 0));
        assert!(has_head_start(arrival, 0, Some(MB), 240_000, 0));
        assert!(!has_head_start(Arrival::default(), 0, Some(MB), 240_000, 0));
        assert!(!has_head_start(arrival, 0, Some(MB), 0, 0), "durée inconnue");
        assert!(!has_head_start(arrival, 0, Some(MB), u64::MAX, u64::MAX - 1));
    }

    #[test]
    fn pace_follows_the_recent_speed() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut pace = Pace::default();
        pace.note(at(0), 0);
        pace.note(at(500), MB);
        assert_eq!(pace.bytes_per_sec(), None);
        pace.note(at(1_000), 2 * MB);
        assert_eq!(pace.bytes_per_sec(), Some(2 * MB));
        // Le transfert s'arrête : le débit retombe à zéro.
        for ms in (1_500..=6_000).step_by(500) {
            pace.note(at(ms), 2 * MB);
        }
        assert_eq!(pace.bytes_per_sec(), Some(0));
    }
}
