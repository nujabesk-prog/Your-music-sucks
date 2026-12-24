//! Déroulement d'un direct : compte à rebours, capture chez la personne en live, écoute chez les
//! autres, et fin.
//!
//! L'entrée son ne s'ouvre que pour un live demandé ici avec `!live`, ou pendant un test lancé
//! depuis la fenêtre de réglages audio.

use std::collections::HashSet;
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use bytes::Bytes;
use iroh::EndpointId;
use tauri::{AppHandle, Manager};
use uuid::Uuid;

use crate::audio_input::{peak, InputCapture};
use crate::input_monitor::Monitor;
use crate::commands::{emit_room_state, emit_system_chat, skip_track, AppState, ChatEntryKind};
use crate::live::{listen, LiveBlock, LiveSender, Membership};
use crate::live_codec::{LiveEncoder, FULL_BITS, LIGHT_BITS};
use crate::live_playback::LiveFeed;
use crate::p2p_runtime::{broadcast_gossip, host_advance_from, host_now_ms, prefetch_next_queued_track};
use crate::room::{GossipMessage, PlaybackStatus, Track};

/// Un live sans aucun son pendant ce temps laisse la place au morceau suivant.
const SILENCE_LIMIT: Duration = Duration::from_secs(60);
/// En dessous (-50 dB), c'est le souffle d'une carte son, pas de la musique.
const SILENCE_PEAK: f32 = 0.003;
/// Attente du premier son après l'heure prévue : ouvrir une entrée peut être lent.
const FIRST_SOUND_TIMEOUT: Duration = Duration::from_secs(20);
const RETRY_DELAY: Duration = Duration::from_secs(1);
/// Temps laissé à la personne en live pour annoncer elle-même la fin.
const END_GRACE: Duration = Duration::from_secs(3);
/// Sans lecture du niveau pendant ce temps, la fenêtre de réglages est fermée : le test s'arrête.
const TEST_IDLE_LIMIT: Duration = Duration::from_secs(2);

/// État local des directs et de l'entrée son.
pub struct LiveControl {
    /// Lives demandés sur cet ordinateur : un autre membre ne peut pas ouvrir l'entrée à distance.
    requested: Mutex<HashSet<Uuid>>,
    /// Heure de début du live en cours, éventuellement à venir.
    starts_at: Mutex<Option<(Uuid, Instant)>>,
    performing: AtomicBool,
    /// Changé à chaque nouveau choix d'entrée, pour l'appliquer même en plein live.
    input_version: AtomicU64,
    /// Changé quand « M'entendre » ou la sortie son change, pour ne pas couper l'entrée.
    monitor_version: AtomicU64,
    /// Niveau le plus fort depuis la dernière lecture.
    level: AtomicU32,
    test: AtomicU64,
    level_read_at: Mutex<Instant>,
}

impl Default for LiveControl {
    fn default() -> Self {
        Self {
            requested: Mutex::default(),
            starts_at: Mutex::default(),
            performing: AtomicBool::new(false),
            input_version: AtomicU64::new(0),
            monitor_version: AtomicU64::new(0),
            level: AtomicU32::new(0),
            test: AtomicU64::new(0),
            level_read_at: Mutex::new(Instant::now()),
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl LiveControl {
    pub fn allow(&self, track_id: Uuid) {
        lock(&self.requested).insert(track_id);
    }

    /// Oublie les lives demandés, en quittant le salon.
    pub fn forget(&self) {
        lock(&self.requested).clear();
        *lock(&self.starts_at) = None;
    }

    pub fn input_changed(&self) {
        self.input_version.fetch_add(1, Ordering::Relaxed);
    }

    pub fn monitor_changed(&self) {
        self.monitor_version.fetch_add(1, Ordering::Relaxed);
    }

    fn note_level(&self, peak: f32) {
        // Les flottants positifs se comparent comme leurs bits.
        self.level.fetch_max(peak.to_bits(), Ordering::Relaxed);
    }

    /// Niveau de l'entrée, de 0 à 1, depuis la lecture précédente.
    pub fn take_level(&self) -> f32 {
        *lock(&self.level_read_at) = Instant::now();
        f32::from_bits(self.level.swap(0, Ordering::Relaxed))
    }

    pub fn stop_test(&self) {
        self.test.fetch_add(1, Ordering::Relaxed);
    }

    fn is_testing(&self, test: u64) -> bool {
        self.test.load(Ordering::Relaxed) == test
            && !self.performing.load(Ordering::Relaxed)
            && lock(&self.level_read_at).elapsed() < TEST_IDLE_LIMIT
    }
}

/// Ouvre l'entrée choisie pour en mesurer le niveau, sans rien envoyer ni garder.
pub async fn start_input_test(app: &AppHandle) -> Result<(), String> {
    let state = app.state::<AppState>();
    let test = state.live.test.fetch_add(1, Ordering::Relaxed) + 1;
    if state.live.performing.load(Ordering::Relaxed) {
        return Ok(());
    }
    state.live.take_level();
    let (opened, result) = tokio::sync::oneshot::channel();
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let mut input = match InputCapture::open(&state.input_choice()) {
            Ok(input) => input,
            Err(err) => {
                tracing::warn!("Test de l'entrée son impossible: {err:#}");
                let _ = opened.send(false);
                return;
            }
        };
        // Ouvrir l'entrée a pu prendre plus longtemps que la limite d'inactivité.
        *lock(&state.live.level_read_at) = Instant::now();
        let _ = opened.send(true);
        let mut block = Vec::new();
        let mut hearing = Hearing::default();
        while state.live.is_testing(test) {
            hearing.follow(&app, &input);
            match input.read_block(&mut block) {
                Ok(true) => state.live.note_level(peak(&block)),
                Ok(false) => {}
                Err(_) => return,
            }
        }
    });
    match result.await {
        Ok(true) => Ok(()),
        _ => Err(INPUT_ERROR.to_string()),
    }
}

/// « M'entendre » : ouvre et ferme l'écoute selon les réglages, sans toucher à l'entrée.
#[derive(Default)]
struct Hearing {
    monitor: Option<Monitor>,
    /// Réglages appliqués ; `None` avant le premier passage.
    version: Option<u64>,
    retry_at: Option<Instant>,
}

impl Hearing {
    fn follow(&mut self, app: &AppHandle, input: &InputCapture) {
        let state = app.state::<AppState>();
        let version = state.live.monitor_version.load(Ordering::Relaxed);
        if self.monitor.as_ref().is_some_and(Monitor::has_failed) {
            self.monitor = None;
            self.retry_at = Some(Instant::now() + RETRY_DELAY);
        }
        let must_retry = self.retry_at.is_some_and(|at| Instant::now() >= at);
        if self.version == Some(version) && !must_retry {
            return;
        }
        self.version = Some(version);
        self.retry_at = None;
        self.monitor = None;
        let settings = state.storage.load_settings();
        if !settings.monitor_input || !state.input_choice().can_be_monitored() {
            return;
        }
        match Monitor::open(input.tap(), settings.output_device.as_deref(), state.audio_volume.clone()) {
            Ok(monitor) => self.monitor = Some(monitor),
            Err(err) => {
                tracing::warn!("Écoute de l'entrée impossible: {err:#}");
                self.retry_at = Some(Instant::now() + RETRY_DELAY);
            }
        }
    }
}

const INPUT_ERROR: &str = "Impossible d'ouvrir l'entrée son. Choisissez-en une autre dans les réglages audio.";

/// Arrête le live quand il est détruit, quelle que soit la raison.
struct Performing<'a>(&'a LiveControl);

impl<'a> Performing<'a> {
    fn new(live: &'a LiveControl) -> Self {
        live.performing.store(true, Ordering::Relaxed);
        Self(live)
    }
}

impl Drop for Performing<'_> {
    fn drop(&mut self) {
        self.0.performing.store(false, Ordering::Relaxed);
    }
}

fn is_wanted(state: &AppState, track_id: Uuid) -> bool {
    state.tracker().is_wanted(track_id)
}

async fn is_member(state: &AppState, peer: &str) -> bool {
    state.room.lock().await.state().peers.contains_key(peer)
}

/// Déroule le live `track`, devenu le morceau actif, jusqu'à ce qu'un autre le remplace.
pub async fn run(app: AppHandle, track: Track) {
    host_start(&app, track.id).await;
    prefetch_next_queued_track(app.clone());
    let Some(starts_at) = wait_for_schedule(&app, track.id).await else {
        return;
    };
    let state = app.state::<AppState>();
    *lock(&state.live.starts_at) = Some((track.id, starts_at));
    state.media_keys.sync_state(Some(&track), PlaybackStatus::Playing, 0);

    let is_own = state.room.lock().await.state().local_peer_id == track.added_by;
    if !is_own {
        hear(&app, &track, starts_at).await;
    } else if lock(&state.live.requested).contains(&track.id) {
        perform(&app, track.id, starts_at).await;
    } else {
        // Demandé avant un redémarrage de l'app, ou par un autre membre en notre nom.
        tracing::warn!("Live non demandé sur cet ordinateur : passé sans ouvrir l'entrée son.");
        skip_track(&app, Some(track.id)).await;
    }
}

/// Côté hôte : fixe l'heure de début et l'annonce au salon.
async fn host_start(app: &AppHandle, track_id: Uuid) {
    let state = app.state::<AppState>();
    let Some(now) = host_now_ms(&state, true).await else {
        return;
    };
    let snapshot = {
        let mut room = state.room.lock().await;
        let rs = room.state();
        let live = rs.playback.current_live().filter(|t| t.id == track_id).and_then(|t| t.live);
        let Some(live) = live.filter(|_| rs.is_host && rs.playback.status == PlaybackStatus::Buffering)
        else {
            return;
        };
        room.start_playback(track_id, now + u64::from(live.delay_secs) * 1_000, 0);
        room.state().clone()
    };
    emit_room_state(app, &snapshot).await;
    broadcast_gossip(&state, &GossipMessage::StateSync { state: snapshot }).await;
}

/// Nouvel hôte élu pendant un live : l'heure de début passe sur sa propre horloge.
pub async fn take_over(app: &AppHandle, track_id: Uuid) {
    let state = app.state::<AppState>();
    let starts_at = lock(&state.live.starts_at).filter(|(id, _)| *id == track_id);
    let (Some((_, starts_at)), Some(now)) = (starts_at, host_now_ms(&state, true).await) else {
        // L'ancien hôte est parti avant d'annoncer le début.
        host_start(app, track_id).await;
        return;
    };
    let remaining = starts_at.saturating_duration_since(Instant::now()).as_millis() as u64;
    let elapsed = starts_at.elapsed().as_millis() as u64;
    state.room.lock().await.start_playback(track_id, now + remaining, elapsed);
}

/// Attend que l'hôte ait annoncé l'heure de début. `None` si le live n'est plus d'actualité.
async fn wait_for_schedule(app: &AppHandle, track_id: Uuid) -> Option<Instant> {
    let state = app.state::<AppState>();
    while is_wanted(&state, track_id) {
        let (is_host, playback) = {
            let room = state.room.lock().await;
            (room.state().is_host, room.state().playback.clone())
        };
        let is_current = playback.current_track.as_ref().is_some_and(|t| t.id == track_id);
        let start = playback.host_start_at_ms.filter(|_| is_current && playback.status == PlaybackStatus::Playing);
        if let (Some(start), Some(now)) = (start, host_now_ms(&state, is_host).await) {
            // Une heure aberrante reçue d'un pair ne doit pas bloquer le live.
            let longest = u64::from(crate::room::MAX_LIVE_DELAY_SECS) * 1_000;
            let remaining = Duration::from_millis(start.saturating_sub(now).min(longest));
            return Some(Instant::now() + remaining);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    None
}

/// Attend que le live ne soit plus le morceau en cours sur cet ordinateur.
async fn until_unwanted(state: &AppState, track_id: Uuid) {
    while is_wanted(state, track_id) {
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

enum LiveEnd {
    /// Terminé par une commande, un vote ou la sortie du salon.
    Unwanted,
    Silent,
    InputFailed,
}

/// Côté personne en live. Rien n'est joué ici : ni écho, ni larsen.
async fn perform(app: &AppHandle, track_id: Uuid, starts_at: Instant) {
    let state = app.state::<AppState>();
    let Some((_, broadcaster)) = state.p2p.lock().await.live_session() else {
        return;
    };
    let room_app = app.clone();
    let membership: Membership = Arc::new(move |peer| {
        let app = room_app.clone();
        Box::pin(async move {
            is_member(&app.state::<AppState>(), &peer.to_string()).await
        })
    });
    // Ouvert dès le compte à rebours, pour que chacun soit déjà connecté au premier son.
    let sender = broadcaster.open(track_id, membership);
    tokio::select! {
        () = tokio::time::sleep_until(starts_at.into()) => {}
        () = until_unwanted(&state, track_id) => return,
    }

    let capture_app = app.clone();
    let end = tauri::async_runtime::spawn_blocking(move || {
        capture(&capture_app, track_id, &sender)
    })
    .await
    .unwrap_or(LiveEnd::InputFailed);
    let reason = match end {
        LiveEnd::Unwanted => return,
        LiveEnd::Silent => "Aucun son depuis une minute : votre live est terminé.",
        LiveEnd::InputFailed => INPUT_ERROR,
    };
    emit_system_chat(app, ChatEntryKind::System, reason.to_string(), None);
    skip_track(app, Some(track_id)).await;
}

/// Capte l'entrée et l'envoie, sur un fil dédié.
fn capture(app: &AppHandle, track_id: Uuid, sender: &LiveSender) -> LiveEnd {
    let state = app.state::<AppState>();
    let state: &AppState = &state;
    let _performing = Performing::new(&state.live);
    let mut last_sound = Instant::now();
    let mut block = Vec::new();
    loop {
        let version = state.live.input_version.load(Ordering::Relaxed);
        let opened = InputCapture::open(&state.input_choice()).and_then(|input| {
            let encoder = LiveEncoder::new(input.format(), FULL_BITS)?;
            Ok((input, encoder))
        });
        let (mut input, mut encoder) = match opened {
            Ok(opened) => opened,
            Err(err) => {
                tracing::warn!("Entrée son inutilisable: {err:#}");
                return LiveEnd::InputFailed;
            }
        };
        let mut light_encoder: Option<LiveEncoder> = None;
        let mut hearing = Hearing::default();
        while state.live.input_version.load(Ordering::Relaxed) == version {
            if !is_wanted(state, track_id) {
                return LiveEnd::Unwanted;
            }
            hearing.follow(app, &input);
            match input.read_block(&mut block) {
                Ok(true) => {}
                Ok(false) => continue,
                Err(err) => {
                    tracing::warn!("Entrée son perdue: {err:#}");
                    return LiveEnd::InputFailed;
                }
            }
            let level = peak(&block);
            state.live.note_level(level);
            if level >= SILENCE_PEAK {
                last_sound = Instant::now();
            } else if last_sound.elapsed() >= SILENCE_LIMIT {
                return LiveEnd::Silent;
            }
            if !sender.has_listeners() {
                continue;
            }
            if !sender.needs_light() {
                light_encoder = None;
            } else if light_encoder.is_none() {
                light_encoder = LiveEncoder::new(input.format(), LIGHT_BITS).ok();
            }
            match encoder.encode(&block) {
                Ok(full) => sender.send(LiveBlock {
                    format: input.format(),
                    full: Bytes::from(full),
                    light: light_encoder
                        .as_mut()
                        .and_then(|encoder| encoder.encode(&block).ok())
                        .map(Bytes::from),
                }),
                Err(err) => tracing::warn!("Bloc du live perdu: {err:#}"),
            }
        }
    }
}

/// Côté auditeur : joue le live, en se reconnectant après une coupure.
async fn hear(app: &AppHandle, track: &Track, starts_at: Instant) {
    let state = app.state::<AppState>();
    let (packets, feed) = LiveFeed::new();
    {
        let audio = state.audio.lock().await;
        if !is_wanted(&state, track.id) {
            return;
        }
        audio.set_normalization_gain(1.0);
        audio.play_live(feed);
    }

    let mut last_sound = starts_at;
    let mut failures = 0;
    while is_wanted(&state, track.id) {
        let Some((endpoint, _)) = state.p2p.lock().await.live_session() else {
            return;
        };
        // Un morceau forgé ne doit pas nous connecter à un inconnu, qui verrait notre adresse.
        let is_present = is_member(&state, &track.added_by).await;
        let performer = EndpointId::from_str(&track.added_by).ok().filter(|_| is_present);
        let first_sound = starts_at.saturating_duration_since(Instant::now()) + FIRST_SOUND_TIMEOUT;
        let mut heard = false;
        let mut ended = false;
        if let Some(performer) = performer {
            let listening = listen(&endpoint, performer, track.id, first_sound, &packets, || {
                heard = true;
                last_sound = Instant::now();
            });
            tokio::select! {
                result = listening => match result {
                    Ok(()) => ended = true,
                    Err(err) => tracing::info!("Live interrompu: {err:#}"),
                },
                () = until_unwanted(&state, track.id) => return,
            }
        }
        failures = if heard { 0 } else { failures + 1 };

        // L'hôte libère la place si la personne en live n'a pas pu le faire elle-même.
        let is_host = state.room.lock().await.state().is_host;
        let is_lost = (performer.is_none() && failures > 1) || last_sound.elapsed() >= SILENCE_LIMIT;
        if is_host && (ended || is_lost) {
            tokio::time::sleep(END_GRACE).await;
            if is_wanted(&state, track.id) {
                let text = format!("Live terminé, plus aucun son : {}.", track.added_by_name);
                emit_system_chat(app, ChatEntryKind::System, text, None);
                host_advance_from(app, track.id).await;
            }
            return;
        }
        tokio::time::sleep(RETRY_DELAY).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_keeps_the_loudest_peak_between_two_readings() {
        let live = LiveControl::default();
        for peak in [0.2, 0.8, 0.0, 0.5] {
            live.note_level(peak);
        }
        assert_eq!(live.take_level(), 0.8);
        assert_eq!(live.take_level(), 0.0);
    }

    #[test]
    fn an_input_test_stops_for_a_live_or_when_nobody_looks() {
        let live = LiveControl::default();
        assert!(live.is_testing(0));
        {
            let _performing = Performing::new(&live);
            assert!(!live.is_testing(0));
        }
        assert!(live.is_testing(0));
        *lock(&live.level_read_at) = Instant::now() - TEST_IDLE_LIMIT;
        assert!(!live.is_testing(0));
        live.take_level();
        live.stop_test();
        assert!(!live.is_testing(0));
    }
}
