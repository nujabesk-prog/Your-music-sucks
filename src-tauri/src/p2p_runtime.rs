//! Orchestration réseau P2P temps réel :
//! - Boucle de réception `iroh-gossip` (chat, `StateSync`, votes, déconnexions)
//! - Calibrage horloge monotone (`ClockPing`/`ClockPong` sur `Instant`)
//! - Ready Check (attend les membres qui reçoivent encore le morceau) et démarrage planifié
//! - Heartbeat Sync toutes les 5 secondes avec recalage silencieux (> 100 ms)

use std::convert::Infallible;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures_lite::StreamExt;
use iroh::EndpointId;
use iroh_gossip::{Event, GossipReceiver};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::watch;
use uuid::Uuid;

use crate::audio::compute_normalization_gain;
use crate::audio_decode::verify_incoming_audio;
use crate::commands::{
    AppState, ChatEntry, ChatEntryKind, EVENT_CHAT_MESSAGE, EVENT_COVER_READY, EVENT_P2P_STATUS,
    announce_tools_download, emit_room_state, emit_system_chat,
};
use crate::cover_art::store_validated_cover;
use crate::cover_lookup::CoverLookupQuery;
use crate::incoming::{IncomingFile, Pace};
use crate::live_runtime;
use crate::p2p::{P2pStatus, NOT_AUDIO_ERROR};
use crate::p2p_directory::spawn_public_room_announcer;
use crate::p2p_guards::{
    decode_gossip_payload, is_authorized_play_request, sanitize_cover_url_option, ReadyWait,
};
use crate::p2p_sync::{compute_heartbeat_correction, displayed_position_ms, position_at_host_time};
use crate::room::{
    DisconnectOutcome, DownloadProgress, GossipMessage, PlaybackStatus, QueueEdit, QueueMode, RoomManager,
    SkipOutcome, Track,
};
use crate::storage::{COVER_CACHE_MAX_BYTES, enforce_lru_cache_limit};
use crate::track_downloads::{start_download, TrackDownload};
use crate::ytdlp::classify_query;

/// Marge laissée à un invité en retard pour se placer avant de démarrer.
const CATCH_UP_MARGIN_MS: u64 = 400;
/// Attente maximale (x 100 ms) d'une première mesure de l'horloge de l'hôte.
const CLOCK_WAIT_ATTEMPTS: u32 = 50;
/// Délai de départ quand un membre reçoit encore le morceau : l'annonce attend derrière lui dans
/// le relais, 2 secondes d'après les mesures.
const BUSY_START_DELAY_MS: u64 = 3_000;
/// Retard d'un ordre de départ au-delà duquel un invité vise la position actuelle du salon.
const LATE_START_MS: u64 = 100;
/// Délai maximal accepté pour un départ planifié.
const MAX_START_DELAY_MS: u64 = 5_000;
/// Rythme auquel un membre annonce l'avancement de sa réception.
const DOWNLOAD_REPORT_INTERVAL: Duration = Duration::from_secs(1);
/// Rythme auquel l'avance d'un morceau en cours de réception est mesurée.
const HEAD_START_CHECK: Duration = Duration::from_millis(250);
/// Rythme auquel un morceau joué pendant sa réception vérifie que le son ne manque pas.
const STARVATION_CHECK: Duration = Duration::from_millis(200);
/// Contrôles de suite sans son : un déplacement normal n'en dure qu'un.
const STARVATION_CHECKS: u32 = 2;
/// Attente maximale de l'ouverture de la sortie audio avant de se dire prêt.
const OUTPUT_OPEN_TIMEOUT: Duration = Duration::from_secs(3);
/// Longueur maximale d'un pseudo reçu d'un pair.
const MAX_PEER_NAME_CHARS: usize = 40;
/// Aller-retour maximal pris en compte dans la marge de démarrage.
const MAX_REPORTED_RTT_MS: u64 = 5_000;

/// Diffuse un `GossipMessage` via la session Iroh active sans retenir le verrou longtemps.
pub async fn broadcast_gossip(state: &AppState, msg: &GossipMessage) {
    let sender = state.p2p.lock().await.sender_clone();
    if let Some(sender) = sender {
        if let Ok(bytes) = serde_json::to_vec(msg) {
            if let Err(err) = sender.broadcast(bytes::Bytes::from(bytes)).await {
                tracing::warn!("Échec diffusion gossip: {err}");
            }
        }
    }
}

/// Calcule le `host_start_at_ms` côté hôte adapté au RTT maximal connu des pairs.
async fn host_scheduled_start_ms(state: &AppState) -> u64 {
    let p2p = state.p2p.lock().await;
    let max_rtt = p2p
        .peer_rtts()
        .and_then(|rtts| rtts.lock().ok().and_then(|m| m.values().copied().max()))
        .unwrap_or(80);
    p2p.clock()
        .and_then(|c| c.lock().ok().map(|clk| clk.compute_scheduled_start_ms(max_rtt)))
        .unwrap_or(300)
}

/// Heure actuelle sur l'horloge de l'hôte. `None` si un invité n'a encore aucune mesure.
pub async fn host_now_ms(state: &AppState, is_host: bool) -> Option<u64> {
    let clock = state.p2p.lock().await.clock()?;
    let clk = clock.lock().ok()?;
    if is_host {
        Some(clk.local_now_ms())
    } else if clk.has_samples() {
        Some(clk.estimated_host_now_ms())
    } else {
        None
    }
}

async fn is_local_host(state: &AppState) -> bool {
    state.room.lock().await.state().is_host
}

/// Planifie le démarrage audio local à l'instant exact correspondant à `host_start_at_ms`.
///
/// Sans effet tant que le morceau actif n'est pas chargé : `catch_up_if_playing` prend alors le
/// relais dès la fin du téléchargement. Une pause ou un autre départ annule celui-ci.
pub fn schedule_local_play(app: AppHandle, host_start_at_ms: u64, seek_pos_ms: Option<u64>) {
    let epoch = app.state::<AppState>().next_play_epoch();
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let (is_host, track_id) = {
            let room = state.room.lock().await;
            let rs = room.state();
            (rs.is_host, rs.playback.current_track.as_ref().map(|t| t.id))
        };
        let Some(track_id) = track_id else {
            return;
        };

        let host_now = host_now_ms(&state, is_host).await;
        let is_late = host_now.is_some_and(|now| now > host_start_at_ms.saturating_add(LATE_START_MS));
        if is_late && !is_host && state.is_current_epoch(epoch) {
            catch_up_if_playing(&app, track_id).await;
            return;
        }

        // Le déplacement se fait tout de suite, en silence : le tampon est prêt à l'heure dite.
        if let Some(pos) = seek_pos_ms {
            let audio = state.audio.lock().await;
            if !state.is_current_epoch(epoch) || !state.tracker().is_loaded(track_id) {
                return;
            }
            audio.pause();
            audio.seek(pos);
        }

        let delay_ms = host_now_ms(&state, is_host)
            .await
            .map_or(0, |now| host_start_at_ms.saturating_sub(now));
        // Borne une heure de départ aberrante reçue d'un pair.
        tokio::time::sleep(Duration::from_millis(delay_ms.min(MAX_START_DELAY_MS))).await;

        let audio = state.audio.lock().await;
        if state.is_current_epoch(epoch) && state.tracker().is_loaded(track_id) {
            audio.play();
        }
    });
}

/// Rejoint la lecture en cours : invité qui finit de télécharger après le départ, ou qui entre
/// au milieu d'un morceau. Sans effet si le salon ne joue pas `track_id`.
async fn catch_up_if_playing(app: &AppHandle, track_id: Uuid) {
    let state = app.state::<AppState>();
    let is_host = is_local_host(&state).await;

    let mut host_now = host_now_ms(&state, is_host).await;
    let mut attempts = 0;
    while host_now.is_none() && attempts < CLOCK_WAIT_ATTEMPTS {
        tokio::time::sleep(Duration::from_millis(100)).await;
        host_now = host_now_ms(&state, is_host).await;
        attempts += 1;
    }
    let Some(host_now) = host_now else {
        tracing::warn!("Horloge de l'hôte inconnue : départ repoussé au prochain heartbeat.");
        return;
    };

    let (host_start_at_ms, target_ms) = {
        let room = state.room.lock().await;
        let playback = &room.state().playback;
        let Some(track) = playback.current_track.as_ref().filter(|t| t.id == track_id) else {
            return;
        };
        if playback.status != PlaybackStatus::Playing || !state.tracker().is_loaded(track_id) {
            return;
        }
        let planned = playback.host_start_at_ms.unwrap_or(host_now);
        let start_at = host_now.saturating_add(CATCH_UP_MARGIN_MS).max(planned);
        let target = position_at_host_time(playback.position_ms, planned, start_at);
        if track.duration_ms > 0 && target >= track.duration_ms {
            return;
        }
        (start_at, target)
    };
    schedule_local_play(app.clone(), host_start_at_ms, Some(target_ms));
}

/// Aligne le moteur audio local sur le morceau actif du salon (après entrée ou `StateSync`).
pub async fn sync_local_playback(app: &AppHandle) {
    let state = app.state::<AppState>();
    let snapshot = state.room.lock().await.state().clone();
    for queued in &snapshot.queue {
        ensure_track_cover_downloaded(app.clone(), queued.clone());
    }
    match snapshot.playback.current_track {
        // Sans effet si ce morceau est déjà chargé ou en préparation.
        Some(track) => prepare_track_for_playback(app.clone(), track),
        None => {
            state.stop_playback().await;
            state.media_keys.sync_state(None, PlaybackStatus::Idle, 0);
        }
    }
}

/// Côté hôte : passe au morceau suivant si `finished_id` est encore actif, et l'annonce.
pub async fn host_advance_from(app: &AppHandle, finished_id: Uuid) {
    let state = app.state::<AppState>();
    let snapshot = {
        let mut room = state.room.lock().await;
        if !room.state().is_host || !room.advance_if_current(finished_id) {
            return;
        }
        room.state().clone()
    };
    emit_room_state(app, &snapshot).await;
    broadcast_gossip(&state, &GossipMessage::StateSync { state: snapshot }).await;
    sync_local_playback(app).await;
}

/// Côté hôte : applique un changement à la file et l'annonce au salon s'il est accepté.
async fn host_change_queue(app: &AppHandle, change: impl FnOnce(&mut RoomManager) -> bool) {
    let state = app.state::<AppState>();
    let snapshot = {
        let mut room = state.room.lock().await;
        if !room.state().is_host || !change(&mut room) {
            return;
        }
        room.state().clone()
    };
    emit_room_state(app, &snapshot).await;
    broadcast_gossip(&state, &GossipMessage::StateSync { state: snapshot }).await;
    prefetch_next_queued_track(app.clone());
}

/// Change l'ordre de passage. Sans effet ailleurs que chez l'hôte.
pub async fn set_queue_mode(app: &AppHandle, mode: QueueMode) {
    host_change_queue(app, |room| {
        room.set_queue_mode(mode);
        true
    })
    .await;
}

/// Modifie la file au nom de l'utilisateur local : l'hôte l'applique, un invité la lui demande.
pub async fn edit_queue(app: &AppHandle, edit: QueueEdit) {
    let state = app.state::<AppState>();
    let (requester_id, is_host) = {
        let room = state.room.lock().await;
        (room.state().local_peer_id.clone(), room.state().is_host)
    };
    if is_host {
        host_change_queue(app, |room| room.edit_queue(&requester_id, edit)).await;
    } else {
        broadcast_gossip(&state, &GossipMessage::QueueEdit { requester_id, edit }).await;
    }
}

/// Côté hôte : confirme le morceau suivant après un vote. Un invité a pu avancer avec une file
/// que l'hôte venait de modifier.
pub async fn host_confirm_skip(state: &AppState, outcome: &SkipOutcome) {
    if !matches!(
        outcome,
        SkipOutcome::OwnerSkip { .. } | SkipOutcome::VotePassed { .. }
    ) {
        return;
    }
    let snapshot = state.room.lock().await.state().clone();
    if snapshot.is_host {
        broadcast_gossip(state, &GossipMessage::StateSync { state: snapshot }).await;
    }
}

/// Annonce d'un morceau, ou d'un live, terminé par la personne qui l'a ajouté.
pub fn owner_skip_text(track: &Track) -> String {
    match track.live {
        Some(_) => format!("Live terminé : {}.", track.added_by_name),
        None => format!("Morceau passé par son auteur : {}", track.title),
    }
}

/// Boucle côté hôte enchaînant automatiquement le morceau suivant à la fin du morceau en cours.
pub fn spawn_host_track_end_loop(app: AppHandle) -> tauri::async_runtime::JoinHandle<()> {
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_millis(200));
        loop {
            interval.tick().await;
            let state = app.state::<AppState>();
            let active_id = {
                let room = state.room.lock().await;
                let rs = room.state();
                (rs.is_host && rs.playback.status == PlaybackStatus::Playing)
                    .then(|| rs.playback.current_track.as_ref().map(|t| t.id))
                    .flatten()
            };
            let Some(track_id) = active_id else {
                continue;
            };
            let ended = {
                let audio = state.audio.lock().await;
                state.tracker().is_loaded(track_id) && audio.playback_ended()
            };
            if ended {
                // Tâche séparée : fermer le salon interrompt cette boucle, pas une transition.
                let next_app = app.clone();
                tauri::async_runtime::spawn(async move {
                    host_advance_from(&next_app, track_id).await;
                });
            }
        }
    })
}

/// Déclenche le démarrage synchronisé côté hôte si le morceau `track_id` est encore en `Buffering`.
pub async fn host_maybe_launch_track(app: &AppHandle, track_id: Uuid, force_timeout: bool) {
    let state = app.state::<AppState>();
    // L'hôte est la référence de temps : il ne démarre jamais sans avoir lui-même le morceau.
    if !state.tracker().is_loaded(track_id) {
        return;
    }
    let mut host_start_at_ms = host_scheduled_start_ms(&state).await;
    let busy_start_at_ms = host_now_ms(&state, true).await.unwrap_or(0) + BUSY_START_DELAY_MS;
    let snapshot = {
        let mut room = state.room.lock().await;
        let rs = room.state();
        if rs.playback.ready_while_receiving {
            host_start_at_ms = host_start_at_ms.max(busy_start_at_ms);
        }
        let should_start = rs.is_host
            && rs.playback.status == PlaybackStatus::Buffering
            && (force_timeout || rs.all_peers_ready());
        if !should_start || !room.start_playback(track_id, host_start_at_ms, 0) {
            return;
        }
        room.state().clone()
    };

    emit_room_state(app, &snapshot).await;
    broadcast_gossip(
        &state,
        &GossipMessage::StartPlayback {
            track_id,
            host_start_at_ms,
            position_ms: 0,
        },
    )
    .await;
    schedule_local_play(app.clone(), host_start_at_ms, None);
}

/// Précharge silencieusement en arrière-plan le blob `iroh-blobs` du premier morceau
/// de la file d'attente (`queue[0]`) pour rendre la transition instantanée.
pub fn prefetch_next_queued_track(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        // Le morceau en cours passe d'abord : précharger le suivant ralentirait sa réception.
        let next_track = loop {
            let (current, next) = {
                let room = state.room.lock().await;
                let rs = room.state();
                let current = rs.playback.current_track.as_ref().map(|t| t.id);
                (current, rs.queue.front().cloned())
            };
            let receiving = current.and_then(|id| state.downloads().get(&id).cloned());
            match receiving {
                Some(mut download) => {
                    let _ = download.finished().await;
                }
                None => break next,
            }
        };
        let Some(track) = next_track.filter(|t| t.blob_hash.is_some()) else {
            return;
        };

        let already_cached = state
            .track_files
            .lock()
            .await
            .get(&track.id)
            .is_some_and(|p| p.is_file());
        if already_cached {
            return;
        }
        let received = match start_download(&app, &track).await {
            Ok(mut download) => download.finished().await,
            Err(err) => Err(err),
        };
        match received {
            Ok(_) => tracing::debug!("Préchargement terminé : {}", track.title),
            Err(err) => tracing::debug!("Préchargement ignoré ({}) : {err}", track.title),
        }
    });
}

/// Télécharge et valide en arrière-plan la pochette d'un morceau via `iroh-blobs`
/// sans jamais bloquer la lecture audio ni la synchronisation du salon.
pub fn ensure_track_cover_downloaded(app: AppHandle, track: Track) {
    let (Some(hash_str), Some(ext_str)) = (track.cover_hash.clone(), track.cover_ext.clone())
    else {
        return;
    };

    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let track_id = track.id;

        let already_cached = state
            .track_covers
            .lock()
            .await
            .get(&track_id)
            .is_some_and(|p| p.is_file());
        if already_cached {
            return;
        }

        if !state.in_flight_covers.lock().await.insert(track_id) {
            return;
        }

        let mut providers = Vec::new();
        if let Ok(ep) = EndpointId::from_str(&track.added_by) {
            providers.push(ep);
        }
        if let Some(host_ep) = state.p2p.lock().await.host_endpoint_id() {
            if !providers.contains(&host_ep) {
                providers.push(host_ep);
            }
        }

        let covers_dir = state.storage.covers_cache_dir();
        let res = match state.transfers().await {
            Ok(transfers) => {
                transfers
                    .download_cover_blob(
                        &hash_str,
                        providers,
                        &covers_dir,
                        track_id,
                        Some(ext_str.as_str()),
                    )
                    .await
            }
            Err(err) => Err(err),
        };

        state.in_flight_covers.lock().await.remove(&track_id);

        match res {
            Ok(path) => {
                state.track_covers.lock().await.insert(track_id, path);
                let _ = enforce_lru_cache_limit(&covers_dir, COVER_CACHE_MAX_BYTES);
                let _ = app.emit(EVENT_COVER_READY, track_id.to_string());
            }
            Err(err) => {
                tracing::debug!("Pochette ignorée pour {track_id}: {err}");
            }
        }
    });
}

/// Recherche en tâche de fond une pochette de repli pour un fichier local sans image intégrée,
/// la valide, la stocke dans le cache confiné, la publie via `iroh-blobs` et propage uniquement
/// `(track_id, cover_hash, cover_ext)` aux autres membres du salon.
pub fn spawn_online_cover_lookup(
    app: AppHandle,
    track_id: Uuid,
    query: CoverLookupQuery,
    expected_topic: Option<iroh_gossip::TopicId>,
) {
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let Some(validated) = state.cover_lookup.lookup_cover(&query).await else {
            return;
        };

        // Vérifie que nous sommes toujours dans le même salon et que le morceau attend une pochette
        let still_eligible = {
            let current_topic = state.p2p.lock().await.topic_id();
            if current_topic != expected_topic {
                false
            } else {
                let room = state.room.lock().await;
                let rs = room.state();
                let target = rs
                    .playback
                    .current_track
                    .iter()
                    .chain(rs.queue.iter())
                    .find(|t| t.id == track_id);
                target.is_some_and(|t| t.cover_hash.is_none() && t.cover_url.is_none())
            }
        };
        if !still_eligible {
            return;
        }

        let cover_ext = validated.format.ext().to_string();
        let covers_dir = state.storage.covers_cache_dir();
        let stored_path = match tokio::task::spawn_blocking(move || {
            let path = store_validated_cover(&covers_dir, track_id, &validated)?;
            let _ = enforce_lru_cache_limit(&covers_dir, COVER_CACHE_MAX_BYTES);
            Ok::<_, anyhow::Error>(path)
        })
        .await
        {
            Ok(Ok(path)) => path,
            _ => return,
        };

        let Some(cover_hash) = state.share_file(&stored_path).await else {
            return;
        };

        // Re-vérifie l'identité du salon et applique la mise à jour de façon atomique
        if state.p2p.lock().await.topic_id() != expected_topic {
            return;
        }

        let snapshot = {
            let mut room = state.room.lock().await;
            let updated = room.update_track_cover(track_id, cover_hash.clone(), cover_ext.clone());
            updated.map(|_| room.state().clone())
        };
        let Some(snapshot) = snapshot else {
            return;
        };

        state.track_covers.lock().await.insert(track_id, stored_path);
        emit_room_state(&app, &snapshot).await;
        let _ = app.emit(EVENT_COVER_READY, track_id.to_string());

        broadcast_gossip(
            &state,
            &GossipMessage::TrackCoverUpdated {
                track_id,
                cover_hash,
                cover_ext,
            },
        )
        .await;
    });
}

/// Garde une copie du morceau joué si l'utilisateur l'a demandé dans ses réglages.
/// Ne concerne pas ses propres fichiers, déjà sur son disque.
fn keep_played_track(app: AppHandle, track: &Track) {
    let (id, artist, title) = (track.id, track.artist.clone(), track.title.clone());
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let keep = state.storage.load_settings().keep_tracks == Some(true);
        if !keep || !state.is_received_track(id).await {
            return;
        }
        if let Err(err) = state.save_track(id, artist, title).await {
            emit_system_chat(&app, ChatEntryKind::System, err, None);
        }
    });
}

/// Lance le morceau dès que chaque membre l'a reçu, ou quand il ne faut plus attendre les
/// retardataires : ils rejoignent alors la lecture en cours.
fn spawn_ready_wait(app: AppHandle, track_id: Uuid) {
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let since = Instant::now();
        let mut wait = ReadyWait::default();
        loop {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let over = {
                let room = state.room.lock().await;
                let playback = &room.state().playback;
                let still_waiting = playback.status == PlaybackStatus::Buffering
                    && playback.current_track.as_ref().is_some_and(|t| t.id == track_id);
                if !still_waiting {
                    return;
                }
                wait.is_over(playback, since.elapsed())
            };
            // Sans effet tant que l'hôte lui-même n'a pas le morceau.
            host_maybe_launch_track(&app, track_id, over).await;
        }
    });
}

/// Annonce chaque seconde au salon l'avancement de la réception locale. Ne se termine jamais.
async fn report_download(
    app: &AppHandle,
    track_id: Uuid,
    received: watch::Receiver<DownloadProgress>,
) -> Infallible {
    let state = app.state::<AppState>();
    loop {
        tokio::time::sleep(DOWNLOAD_REPORT_INTERVAL).await;
        let progress = *received.borrow();
        let (peer_id, changed) = {
            let mut room = state.room.lock().await;
            let peer_id = room.state().local_peer_id.clone();
            let changed = room.note_download(&peer_id, track_id, progress);
            (peer_id, changed.then(|| room.state().clone()))
        };
        let Some(snapshot) = changed else {
            continue;
        };
        emit_room_state(app, &snapshot).await;
        broadcast_gossip(
            &state,
            &GossipMessage::TrackProgress {
                peer_id,
                track_id,
                progress,
            },
        )
        .await;
    }
}

/// Morceau prêt à être joué.
enum ReadyAudio {
    Complete(PathBuf),
    /// Assez d'avance pour jouer pendant que la réception continue.
    Incoming(TrackDownload, IncomingFile),
}

/// Reçoit `track` jusqu'à pouvoir le jouer, en annonçant l'avancement au salon.
async fn receive_until_playable(app: &AppHandle, track: &Track) -> Result<ReadyAudio, String> {
    let mut download = start_download(app, track).await?;
    let progress = download.progress.clone();
    let file = download.file.clone();
    tokio::select! {
        received = download.finished() => received.map(ReadyAudio::Complete),
        file = playable_early(app, track, file) => Ok(ReadyAudio::Incoming(download.clone(), file)),
        never = report_download(app, track.id, progress) => match never {},
    }
}

/// Attend que le début de `file` soit reconnu comme de l'audio et que l'avance suffise.
/// Ne se termine jamais si le fichier doit être reçu en entier.
async fn playable_early(app: &AppHandle, track: &Track, file: Option<IncomingFile>) -> IncomingFile {
    let Some(file) = file else {
        return std::future::pending().await;
    };
    let checked = file.clone();
    let verdict = tokio::task::spawn_blocking(move || {
        verify_incoming_audio(&checked, Arc::new(AtomicBool::new(false)))
    })
    .await;
    // Un refus n'est prononcé que sur le fichier complet, par le contrôle de réception.
    if !matches!(verdict, Ok(Ok(()))) || !wait_for_head_start(app, track, &file).await {
        return std::future::pending().await;
    }
    file
}

/// Attend une avance suffisante à la position du salon. Faux si le transfert a échoué.
async fn wait_for_head_start(app: &AppHandle, track: &Track, file: &IncomingFile) -> bool {
    let state = app.state::<AppState>();
    let mut pace = Pace::default();
    loop {
        if file.arrival().failed {
            return false;
        }
        let playback = state.room.lock().await.state().playback.clone();
        let host_now = host_now_ms(&state, is_local_host(&state).await).await;
        let position_ms = displayed_position_ms(&playback, host_now);
        if file.has_head_start(&mut pace, track.duration_ms, position_ms) {
            return true;
        }
        tokio::time::sleep(HEAD_START_CHECK).await;
    }
}

fn report_download_error(app: &AppHandle, track_id: Uuid, err: &str) {
    tracing::error!("Réception échouée pour {track_id}: {err}");
    let known = ["Fichier trop volumineux.", "Fichier audio non pris en charge.", NOT_AUDIO_ERROR];
    let text = known
        .into_iter()
        .find(|text| err == *text)
        .unwrap_or("Impossible de récupérer le fichier audio.");
    emit_system_chat(app, ChatEntryKind::System, text.to_string(), None);
}

/// Suit un morceau joué pendant sa réception, jusqu'à la fin du transfert. Si le son vient à
/// manquer, ce poste se tait, refait son avance puis rejoint le salon à la bonne position.
fn watch_incoming_playback(
    app: AppHandle,
    track: Track,
    mut download: TrackDownload,
    file: IncomingFile,
) {
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let mut missing = 0;
        loop {
            let received = tokio::time::timeout(STARVATION_CHECK, download.finished()).await.ok();
            if !state.tracker().is_wanted(track.id) {
                return;
            }
            if let Some(Err(err)) = &received {
                abandon_playback(&app, track.id, err).await;
                return;
            }
            let starved = {
                let audio = state.audio.lock().await;
                state.tracker().is_loaded(track.id) && audio.take_starved() && audio.is_playing()
            };
            missing = if starved { missing + 1 } else { 0 };
            if missing >= STARVATION_CHECKS || (starved && received.is_some()) {
                missing = 0;
                {
                    let audio = state.audio.lock().await;
                    if !state.tracker().is_loaded(track.id) {
                        continue;
                    }
                    state.tracker().mark_waiting(track.id);
                    state.next_play_epoch();
                    audio.pause();
                }
                tracing::info!("Réception trop lente : nouvelle avance avant de rejoindre le salon.");
                if wait_for_head_start(&app, &track, &file).await {
                    state.tracker().mark_loaded(track.id);
                    rejoin_playback(&app, track.id).await;
                }
            }
            if received.is_some() {
                keep_played_track(app.clone(), &track);
                return;
            }
        }
    });
}

/// La réception du morceau en cours a échoué pour de bon.
async fn abandon_playback(app: &AppHandle, track_id: Uuid, err: &str) {
    let state = app.state::<AppState>();
    {
        let audio = state.audio.lock().await;
        if !state.tracker().is_wanted(track_id) {
            return;
        }
        state.next_play_epoch();
        state.tracker().abandon(track_id);
        audio.stop();
    }
    report_download_error(app, track_id, err);
    // Sans effet chez un invité.
    host_advance_from(app, track_id).await;
}

/// Se replace sur la position du salon, en lecture comme en pause.
async fn rejoin_playback(app: &AppHandle, track_id: Uuid) {
    let state = app.state::<AppState>();
    let paused_at = {
        let room = state.room.lock().await;
        let playback = &room.state().playback;
        (playback.status == PlaybackStatus::Paused).then_some(playback.position_ms)
    };
    if let Some(position_ms) = paused_at {
        let audio = state.audio.lock().await;
        if state.tracker().is_loaded(track_id) {
            audio.seek(position_ms);
        }
    }
    catch_up_if_playing(app, track_id).await;
}

/// Prépare un morceau actif (téléchargement `iroh-blobs` si nécessaire, chargement en pause
/// dans `AudioManager`, envoi de `ReadyForTrack`, puis attente des membres côté hôte).
///
/// Sans effet si ce morceau est déjà en préparation ou chargé.
pub fn prepare_track_for_playback(app: AppHandle, track: Track) {
    ensure_track_cover_downloaded(app.clone(), track.clone());
    if !app.state::<AppState>().tracker().begin(track.id) {
        return;
    }
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let track_id = track.id;

        // Coupe le morceau précédent, sauf si un autre a pris la main entre-temps.
        {
            let audio = state.audio.lock().await;
            if !state.tracker().is_wanted(track_id) {
                return;
            }
            state.next_play_epoch();
            audio.stop();
        }
        if track.live.is_some() {
            live_runtime::run(app.clone(), track).await;
            return;
        }

        // 1. Fichier déjà présent, ou reçu par iroh-blobs : la lecture n'attend que quelques
        //    secondes d'avance quand le format et le débit le permettent.
        let existing = state.track_files.lock().await.get(&track_id).cloned();
        let ready = match existing.filter(|path| path.is_file()) {
            Some(path) => Some(ReadyAudio::Complete(path)),
            None if track.blob_hash.is_none() => None,
            None => match receive_until_playable(&app, &track).await {
                Ok(ready) => Some(ready),
                // Salon quitté ou morceau passé pendant le téléchargement.
                Err(_) if !state.tracker().is_wanted(track_id) => return,
                Err(err) => {
                    report_download_error(&app, track_id, &err);
                    None
                }
            },
        };

        // 2. Applique la normalisation audio et prépare le décodeur Symphonia en pause
        let norm_enabled = state.storage.load_settings().audio_normalization;
        let norm_gain = compute_normalization_gain(norm_enabled, &track.source);
        let loaded = ready.is_some();
        let receiving = matches!(ready, Some(ReadyAudio::Incoming(..)));
        let opened = {
            let audio = state.audio.lock().await;
            if !state.tracker().is_wanted(track_id) {
                return;
            }
            if loaded {
                audio.set_normalization_gain(norm_gain);
            } else {
                state.tracker().abandon(track_id);
            }
            match &ready {
                Some(ReadyAudio::Complete(path)) => Some(audio.load_file(path.clone())),
                Some(ReadyAudio::Incoming(_, file)) => Some(audio.load_incoming(file.clone())),
                None => None,
            }
        };
        if let Some(opened) = opened {
            // Ouvrir la sortie audio peut prendre une seconde : se dire prêt avant ferait
            // démarrer ce poste en retard sur les autres.
            let _ = tokio::time::timeout(OUTPUT_OPEN_TIMEOUT, opened).await;
            let audio = state.audio.lock().await;
            if !state.tracker().is_wanted(track_id) {
                return;
            }
            state.tracker().mark_loaded(track_id);
            drop(audio);
        }

        match ready {
            Some(ReadyAudio::Complete(_)) => keep_played_track(app.clone(), &track),
            Some(ReadyAudio::Incoming(download, file)) => {
                watch_incoming_playback(app.clone(), track.clone(), download, file);
            }
            None => {}
        }

        // Met à jour MPRIS / SMTC / macOS Now Playing
        state
            .media_keys
            .sync_state(Some(&track), PlaybackStatus::Buffering, 0);

        // Précharge silencieusement le prochain morceau de la queue
        prefetch_next_queued_track(app.clone());

        // 3. Signale `ReadyForTrack`
        let (local_id, is_host) = {
            let mut room = state.room.lock().await;
            let lid = room.state().local_peer_id.clone();
            let host = room.state().is_host;
            room.mark_peer_ready(&lid, track_id);
            (lid, host)
        };

        broadcast_gossip(
            &state,
            &GossipMessage::ReadyForTrack {
                peer_id: local_id,
                track_id,
                receiving,
            },
        )
        .await;

        if is_host && !loaded {
            // Morceau irrécupérable pour l'hôte : passer au suivant plutôt que bloquer le salon.
            host_advance_from(&app, track_id).await;
            return;
        }
        if is_host {
            // Vérifie immédiatement (cas hôte seul ou tous déjà prêts)
            host_maybe_launch_track(&app, track_id, false).await;

            spawn_ready_wait(app.clone(), track_id);
        } else if loaded {
            // Le salon a pu démarrer sans nous pendant le téléchargement.
            rejoin_playback(&app, track_id).await;
        }
    });
}

/// Lance la boucle de réception des événements `iroh-gossip`.
pub fn spawn_gossip_loop(
    app: AppHandle,
    mut receiver: GossipReceiver,
) -> tauri::async_runtime::JoinHandle<()> {
    tauri::async_runtime::spawn(async move {
        while let Some(event_res) = receiver.next().await {
            let event = match event_res {
                Ok(ev) => ev,
                Err(err) => {
                    tracing::warn!("Erreur stream iroh-gossip: {err}");
                    continue;
                }
            };

            match event {
                Event::NeighborUp(peer_id) => {
                    tracing::info!("Voisin P2P connecté: {peer_id}");
                    let state = app.state::<AppState>();
                    let status = {
                        let mut p2p = state.p2p.lock().await;
                        p2p.set_status(P2pStatus::ConnectedDirect);
                        p2p.status()
                    };
                    let _ = app.emit(EVENT_P2P_STATUS, status);
                    // Un message Gossip envoyé avant cet instant n'atteint personne.
                    if !is_local_host(&state).await {
                        announce_local_peer(&state).await;
                        spawn_clock_calibration(app.clone());
                    }
                }
                Event::NeighborDown(peer_id) => {
                    handle_disconnect(&app, peer_id.to_string()).await;
                }
                Event::Lagged => {
                    tracing::warn!("File de réception iroh-gossip saturée (Event::Lagged)");
                }
                Event::Received(msg) => {
                    let delivered_from = msg.delivered_from;
                    match decode_gossip_payload(&msg.content) {
                        Ok(gossip_msg) => {
                            handle_gossip_message(&app, delivered_from, gossip_msg).await
                        }
                        Err(err) => {
                            tracing::warn!(
                                "Message gossip rejeté depuis {delivered_from} ({} octets): {err}",
                                msg.content.len()
                            );
                        }
                    }
                }
                _ => {}
            }
        }
    })
}

/// Nouvel hôte élu : la lecture en cours devient la référence, sur sa propre horloge.
async fn take_over_playback(app: &AppHandle) {
    let state = app.state::<AppState>();
    let live = state.room.lock().await.state().playback.current_live().map(|t| t.id);
    if let Some(track_id) = live {
        live_runtime::take_over(app, track_id).await;
        return;
    }
    let Some(now) = host_now_ms(&state, true).await else {
        return;
    };
    let position_ms = state.audio.lock().await.position_ms();
    let buffering = {
        let mut room = state.room.lock().await;
        let Some(track_id) = room.state().playback.current_track.as_ref().map(|t| t.id) else {
            return;
        };
        let status = room.state().playback.status;
        if status == PlaybackStatus::Playing && state.tracker().is_loaded(track_id) {
            room.start_playback(track_id, now, position_ms);
        }
        (status == PlaybackStatus::Buffering).then_some(track_id)
    };
    if let Some(track_id) = buffering {
        spawn_ready_wait(app.clone(), track_id);
    }
}

async fn handle_disconnect(app: &AppHandle, peer_id: String) {
    let state = app.state::<AppState>();
    let (outcome, is_host, snapshot) = {
        let mut room = state.room.lock().await;
        let outcome = room.handle_peer_disconnect(&peer_id);
        let is_host = room.state().is_host;
        (outcome, is_host, room.state().clone())
    };

    if let Some(rtts) = state.p2p.lock().await.peer_rtts() {
        if let Ok(mut map) = rtts.lock() {
            map.remove(&peer_id);
        }
    }

    let new_host_info = match outcome {
        DisconnectOutcome::UnknownPeer => return,
        DisconnectOutcome::PeerRemoved { peer, new_host, .. } => {
            emit_system_chat(
                app,
                ChatEntryKind::System,
                format!("{} a quitté le salon.", peer.name),
                None,
            );
            new_host
        }
        DisconnectOutcome::PeerRemovedAndSkipped {
            peer,
            votes,
            required,
            skipped_track,
            next_track,
            new_host,
        } => {
            emit_system_chat(
                app,
                ChatEntryKind::VoteSkip,
                format!(
                    "{} a quitté — nouveau quorum atteint ({votes}/{required}), {} passé.",
                    peer.name, skipped_track.title
                ),
                None,
            );
            if let Some(next) = next_track {
                prepare_track_for_playback(app.clone(), next);
            } else {
                state.stop_playback().await;
            }
            new_host
        }
    };

    // Host Failover : met à jour le nouvel hôte et démarre les boucles hôte si nous sommes élus.
    if let Some(elected) = new_host_info {
        if let Ok(ep_id) = EndpointId::from_str(&elected.id) {
            state.p2p.lock().await.set_host_endpoint_id(ep_id);
        }
        if let Some(clock) = state.p2p.lock().await.clock() {
            if let Ok(mut clk) = clock.lock() {
                clk.reset_samples();
            }
        }
        emit_system_chat(
            app,
            ChatEntryKind::System,
            format!("Migration d'hôte : {} reprend le contrôle du salon.", elected.name),
            None,
        );
        if is_host {
            take_over_playback(app).await;
            let hb = spawn_host_heartbeat_loop(app.clone());
            let track_end = spawn_host_track_end_loop(app.clone());
            let mut p2p = state.p2p.lock().await;
            p2p.register_task(hb);
            p2p.register_task(track_end);
            if snapshot.is_public {
                let ann = spawn_public_room_announcer(app.clone());
                p2p.register_task(ann);
            }
        } else {
            spawn_clock_calibration(app.clone());
        }
    }

    let snapshot = state.room.lock().await.state().clone();
    emit_room_state(app, &snapshot).await;
    if is_host {
        broadcast_gossip(&state, &GossipMessage::StateSync { state: snapshot }).await;
    }
}

fn announce_newcomer(app: &AppHandle, name: &str) {
    emit_system_chat(
        app,
        ChatEntryKind::System,
        format!("{name} a rejoint le salon."),
        None,
    );
}

/// Se présente aux membres du salon (l'hôte répond par l'état complet).
async fn announce_local_peer(state: &AppState) {
    let local_peer = {
        let room = state.room.lock().await;
        let rs = room.state();
        rs.peers.get(&rs.local_peer_id).cloned()
    };
    if let Some(peer) = local_peer {
        broadcast_gossip(state, &GossipMessage::PeerHello { peer }).await;
    }
}

async fn handle_gossip_message(app: &AppHandle, delivered_from: EndpointId, msg: GossipMessage) {
    let state = app.state::<AppState>();

    match msg {
        // Seuls les membres admis par l'hôte connaissent le topic, donc peuvent se présenter.
        GossipMessage::PeerHello { mut peer } => {
            peer.is_host = false;
            peer.name = peer
                .name
                .chars()
                .filter(|c| !c.is_control())
                .take(MAX_PEER_NAME_CHARS)
                .collect();
            let (newcomer, is_host, snapshot) = {
                let mut room = state.room.lock().await;
                let newcomer = !room.state().peers.contains_key(&peer.id);
                if newcomer {
                    room.upsert_peer(peer.clone());
                }
                (newcomer, room.state().is_host, room.state().clone())
            };
            if newcomer {
                emit_room_state(app, &snapshot).await;
                announce_newcomer(app, &peer.name);
            }
            // Répond aussi à un membre connu : il se présente à nouveau quand il a perdu le fil.
            if is_host {
                broadcast_gossip(&state, &GossipMessage::StateSync { state: snapshot }).await;
            }
        }

        GossipMessage::PeerGoodbye { peer_id } => {
            handle_disconnect(app, peer_id).await;
        }

        GossipMessage::StateSync { state: remote } => {
            let (newcomers, known_by_host, next_changed, snapshot) = {
                let mut room = state.room.lock().await;
                if room.state().is_host {
                    return;
                }
                let local_id = room.state().local_peer_id.clone();
                let known_by_host = remote.peers.contains_key(&local_id);
                let newcomers: Vec<String> = remote
                    .peers
                    .values()
                    .filter(|p| p.id != local_id && !room.state().peers.contains_key(&p.id))
                    .map(|p| p.name.clone())
                    .collect();
                let upcoming = |room: &RoomManager| {
                    let rs = room.state();
                    let current = rs.playback.current_track.as_ref().map(|t| t.id);
                    (current, rs.queue.front().map(|t| t.id))
                };
                let before = upcoming(&room);
                room.apply_state_sync(remote);
                let after = upcoming(&room);
                // Un nouveau morceau actif précharge déjà lui-même le suivant.
                let next_changed = before.0 == after.0 && before.1 != after.1;
                (newcomers, known_by_host, next_changed, room.state().clone())
            };
            emit_room_state(app, &snapshot).await;
            for name in newcomers {
                announce_newcomer(app, &name);
            }
            if !known_by_host {
                announce_local_peer(&state).await;
            }
            sync_local_playback(app).await;
            if next_changed {
                prefetch_next_queued_track(app.clone());
            }

            // Rattrape une pause manquée : le salon est en pause, ce poste joue encore.
            let playback = &snapshot.playback;
            if playback.status == PlaybackStatus::Paused {
                let audio = state.audio.lock().await;
                if audio.is_playing() {
                    state.next_play_epoch();
                    audio.pause();
                    audio.seek(playback.position_ms);
                }
            }
        }

        GossipMessage::Chat {
            id,
            sender_name,
            content,
            ..
        } => {
            let is_cmd = content.starts_with('!') || content.starts_with("m!");
            let _ = app.emit(
                EVENT_CHAT_MESSAGE,
                ChatEntry {
                    id,
                    kind: if is_cmd {
                        ChatEntryKind::Command
                    } else {
                        ChatEntryKind::User
                    },
                    sender_name,
                    content,
                    meta: None,
                },
            );
        }

        GossipMessage::PlayRequest {
            requester_id,
            requester_name,
            query,
        } => {
            // Stratégie de distribution unifiée : seul l'hôte télécharge via yt-dlp et distribue en iroh-blobs.
            let delivered_from_id = delivered_from.to_string();
            let (is_host, authorized, queue_full) = {
                let room = state.room.lock().await;
                let rs = room.state();
                let auth = is_authorized_play_request(&rs.peers, &requester_id, &delivered_from_id);
                (rs.is_host, auth, room.is_queue_full())
            };
            if !is_host {
                return;
            }
            if !authorized {
                tracing::warn!(
                    "PlayRequest rejeté : pair non membre du salon (requester={requester_id}, delivered_from={delivered_from_id})"
                );
                return;
            }
            if queue_full {
                emit_system_chat(
                    app,
                    ChatEntryKind::System,
                    "La queue est pleine.".to_string(),
                    None,
                );
                return;
            }
            if let Err(reason) = classify_query(&query) {
                tracing::warn!("PlayRequest rejeté depuis {requester_id} : {reason}");
                return;
            }

            let allowed = state
                .play_request_limiter
                .lock()
                .await
                .check_and_record(&requester_id, Instant::now());
            if !allowed {
                tracing::warn!("PlayRequest limité par débit pour {requester_id}");
                emit_system_chat(
                    app,
                    ChatEntryKind::System,
                    "Patiente un instant avant d'ajouter un autre titre.".to_string(),
                    None,
                );
                return;
            }

            let Ok(download_permit) = Arc::clone(&state.ytdlp_semaphore).try_acquire_owned() else {
                tracing::warn!(
                    "PlayRequest refusé depuis {requester_id} : téléchargements simultanés saturés"
                );
                emit_system_chat(
                    app,
                    ChatEntryKind::System,
                    "Patiente un instant avant d'ajouter un autre titre.".to_string(),
                    None,
                );
                return;
            };

            let app_clone = app.clone();
            tauri::async_runtime::spawn(async move {
                let _permit = download_permit;
                let st = app_clone.state::<AppState>();
                announce_tools_download(&app_clone, &st);
                match st.media.resolve_and_download(&query).await {
                    Ok(resolved) => {
                        let blob_hash = st.share_file(&resolved.file_path).await;
                        let track = Track {
                            id: Uuid::new_v4(),
                            title: resolved.title,
                            artist: resolved.artist,
                            duration_ms: resolved.duration_ms,
                            source: resolved.source,
                            quality: resolved.quality,
                            song: resolved.song,
                            source_url: resolved.source_url,
                            cover_url: sanitize_cover_url_option(resolved.cover_url),
                            cover_hash: None,
                            cover_ext: None,
                            blob_hash,
                            file_ext: resolved.file_ext,
                            live: None,
                            added_by: requester_id,
                            added_by_name: requester_name,
                        };

                        let enqueue_res = {
                            let mut room = st.room.lock().await;
                            room.enqueue_track(track.clone())
                                .map(|active| (active, room.state().clone()))
                        };
                        let (became_active, snapshot) = match enqueue_res {
                            Ok(res) => res,
                            Err(msg) => {
                                emit_system_chat(
                                    &app_clone,
                                    ChatEntryKind::System,
                                    msg.to_string(),
                                    None,
                                );
                                return;
                            }
                        };

                        st.remember_track_file(&track, resolved.file_path).await;

                        emit_room_state(&app_clone, &snapshot).await;
                        broadcast_gossip(&st, &GossipMessage::TrackAdded { track: track.clone() })
                            .await;
                        broadcast_gossip(&st, &GossipMessage::StateSync { state: snapshot }).await;
                        if became_active {
                            prepare_track_for_playback(app_clone, track);
                        }
                    }
                    Err(err) => {
                        tracing::warn!("Échec résolution « {query} » : {err:#}");
                        emit_system_chat(
                            &app_clone,
                            ChatEntryKind::System,
                            format!("Impossible de charger « {query} » : {err}"),
                            None,
                        );
                    }
                }
            });
        }

        GossipMessage::TrackAdded { mut track } => {
            track.sanitize_cover_url();
            track.sanitize_cover_blob();
            let badge = track.badge_label();
            let summary = format!("{} — {}", track.title, track.artist);
            let added_by = track.added_by_name.clone();
            let enqueue_res = {
                let mut room = state.room.lock().await;
                let already_known = room
                    .state()
                    .playback
                    .current_track
                    .as_ref()
                    .is_some_and(|t| t.id == track.id)
                    || room.state().queue.iter().any(|t| t.id == track.id);
                if already_known {
                    return;
                }
                room.enqueue_track(track.clone())
                    .map(|active| (active, room.state().clone()))
            };
            let (became_active, snapshot) = match enqueue_res {
                Ok(res) => res,
                Err(msg) => {
                    tracing::warn!("TrackAdded ignoré : {msg}");
                    return;
                }
            };
            emit_room_state(app, &snapshot).await;
            emit_system_chat(
                app,
                ChatEntryKind::TrackAdded,
                format!("Ajouté : {summary}"),
                Some(format!("{badge} · par {added_by}")),
            );
            if snapshot.is_host {
                broadcast_gossip(&state, &GossipMessage::StateSync { state: snapshot }).await;
            }
            if became_active {
                prepare_track_for_playback(app.clone(), track);
            } else {
                ensure_track_cover_downloaded(app.clone(), track);
                prefetch_next_queued_track(app.clone());
            }
        }

        GossipMessage::TrackCoverUpdated {
            track_id,
            cover_hash,
            cover_ext,
        } => {
            let delivered_from_id = delivered_from.to_string();
            let updated = {
                let mut room = state.room.lock().await;
                if !room.state().peers.contains_key(&delivered_from_id) {
                    None
                } else {
                    room.update_track_cover(track_id, cover_hash, cover_ext)
                        .map(|track| (track, room.state().clone()))
                }
            };

            if let Some((updated_track, snapshot)) = updated {
                emit_room_state(app, &snapshot).await;
                ensure_track_cover_downloaded(app.clone(), updated_track);
            }
        }

        GossipMessage::VoteSkip {
            requester_id,
            track_id,
        } => {
            let (outcome, snapshot) = {
                let mut room = state.room.lock().await;
                let outcome = room.request_skip(&requester_id, track_id);
                (outcome, room.state().clone())
            };
            emit_room_state(app, &snapshot).await;
            host_confirm_skip(&state, &outcome).await;
            match outcome {
                SkipOutcome::OwnerSkip {
                    skipped_track,
                    next_track,
                } => {
                    emit_system_chat(
                        app,
                        ChatEntryKind::VoteSkip,
                        owner_skip_text(&skipped_track),
                        None,
                    );
                    if let Some(next) = next_track {
                        prepare_track_for_playback(app.clone(), next);
                    } else {
                        state.stop_playback().await;
                    }
                }
                SkipOutcome::VoteRecorded {
                    votes, required, ..
                } => {
                    emit_system_chat(
                        app,
                        ChatEntryKind::VoteSkip,
                        format!("Vote pour passer : {votes}/{required}"),
                        None,
                    );
                }
                SkipOutcome::VotePassed {
                    votes,
                    required,
                    skipped_track,
                    next_track,
                } => {
                    emit_system_chat(
                        app,
                        ChatEntryKind::VoteSkip,
                        format!(
                            "Vote adopté ({votes}/{required}) — {} passé.",
                            skipped_track.title
                        ),
                        None,
                    );
                    if let Some(next) = next_track {
                        prepare_track_for_playback(app.clone(), next);
                    } else {
                        state.stop_playback().await;
                    }
                }
                _ => {}
            }
        }

        GossipMessage::QueueEdit { requester_id, edit } => {
            let delivered_from_id = delivered_from.to_string();
            host_change_queue(app, |room| {
                let rs = room.state();
                // L'hôte modifie sa file sans passer par le réseau : personne ne parle en son nom.
                let allowed = requester_id != rs.local_peer_id
                    && is_authorized_play_request(&rs.peers, &requester_id, &delivered_from_id);
                allowed && room.edit_queue(&requester_id, edit)
            })
            .await;
        }

        GossipMessage::Pause { position_ms, .. } => {
            let snapshot = {
                let mut room = state.room.lock().await;
                if !room.pause(position_ms) {
                    return;
                }
                room.state().clone()
            };
            {
                let audio = state.audio.lock().await;
                state.next_play_epoch();
                audio.pause();
            }
            emit_room_state(app, &snapshot).await;
        }

        GossipMessage::Resume {
            position_ms,
            host_start_at_ms,
            ..
        }
        | GossipMessage::Seek {
            position_ms,
            host_start_at_ms,
            ..
        } => {
            let snapshot = {
                let mut room = state.room.lock().await;
                if !room.resume(position_ms, host_start_at_ms) {
                    return;
                }
                room.state().clone()
            };
            emit_room_state(app, &snapshot).await;
            schedule_local_play(app.clone(), host_start_at_ms, Some(position_ms));
        }

        GossipMessage::ReadyForTrack {
            peer_id,
            track_id,
            receiving,
        } => {
            let (is_host, changed) = {
                let mut room = state.room.lock().await;
                let was_receiving = room.state().playback.downloads.contains_key(&peer_id);
                if room.mark_peer_ready(&peer_id, track_id) && receiving {
                    room.note_ready_while_receiving(track_id);
                }
                (room.state().is_host, was_receiving.then(|| room.state().clone()))
            };
            if let Some(snapshot) = changed {
                emit_room_state(app, &snapshot).await;
            }
            if is_host {
                host_maybe_launch_track(app, track_id, false).await;
            }
        }

        GossipMessage::TrackProgress {
            peer_id,
            track_id,
            progress,
        } => {
            let changed = {
                let mut room = state.room.lock().await;
                room.note_download(&peer_id, track_id, progress)
                    .then(|| room.state().clone())
            };
            if let Some(snapshot) = changed {
                emit_room_state(app, &snapshot).await;
            }
        }

        GossipMessage::StartPlayback {
            track_id,
            host_start_at_ms,
            position_ms,
        } => {
            let snapshot = {
                let mut room = state.room.lock().await;
                room.start_playback(track_id, host_start_at_ms, position_ms);
                room.state().clone()
            };
            emit_room_state(app, &snapshot).await;
            state.media_keys.sync_state(
                snapshot.playback.current_track.as_ref(),
                snapshot.playback.status,
                position_ms,
            );
            schedule_local_play(
                app.clone(),
                host_start_at_ms,
                (position_ms > 0).then_some(position_ms),
            );
            prefetch_next_queued_track(app.clone());
        }

        GossipMessage::Heartbeat {
            track_id,
            position_ms,
            host_now_ms: sent_at_ms,
            is_playing,
        } => {
            if !is_playing {
                return;
            }
            let (matches_active, room_playing, snapshot) = {
                let mut room = state.room.lock().await;
                if room.state().is_host {
                    return;
                }
                let status = room.state().playback.status;
                // Un départ plus récent (reprise, saut) est déjà planifié : heartbeat périmé.
                if room.state().playback.host_start_at_ms.is_some_and(|start_at| {
                    start_at > sent_at_ms && start_at - sent_at_ms <= MAX_START_DELAY_MS
                }) {
                    return;
                }
                // Garde le point de départ à jour, et rattrape un `StartPlayback` manqué.
                // Une pause locale n'est jamais annulée par un heartbeat encore en transit.
                let matches = status != PlaybackStatus::Paused
                    && room.start_playback(track_id, sent_at_ms, position_ms);
                let started = matches && status != PlaybackStatus::Playing;
                let is_active = room
                    .state()
                    .playback
                    .current_track
                    .as_ref()
                    .is_some_and(|t| t.id == track_id);
                (is_active, matches, started.then(|| room.state().clone()))
            };
            if !matches_active {
                // Nous avons manqué un changement de morceau : redemande l'état à l'hôte.
                announce_local_peer(&state).await;
                return;
            }
            if let Some(snapshot) = snapshot {
                emit_room_state(app, &snapshot).await;
            }
            if !room_playing || !state.tracker().is_loaded(track_id) {
                return;
            }

            let audio = state.audio.lock().await;
            if audio.playback_ended() {
                return;
            }
            if !audio.is_playing() {
                drop(audio);
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    catch_up_if_playing(&app, track_id).await;
                });
                return;
            }
            // Lu juste avant la position locale, pour comparer deux valeurs du même instant.
            let Some(host_now) = host_now_ms(&state, false).await else {
                return;
            };
            let expected_pos = position_at_host_time(position_ms, sent_at_ms, host_now);
            let local_pos = audio.position_ms();
            if let Some(target_ms) = compute_heartbeat_correction(local_pos, expected_pos) {
                tracing::info!(
                    "Heartbeat Sync : dérive détectée ({local_pos}ms vs {target_ms}ms), recalage silencieux."
                );
                audio.seek(target_ms);
            }
        }

        GossipMessage::ClockPing {
            sender_id,
            seq,
            client_send_ms,
            rtt_ms,
        } => {
            let Some(host_recv_ms) = host_now_ms(&state, true).await else {
                return;
            };
            let sender_is_member = {
                let room = state.room.lock().await;
                if !room.state().is_host {
                    return;
                }
                room.state().peers.contains_key(&sender_id)
            };
            if let Some(rtt) = rtt_ms.filter(|_| sender_is_member) {
                if let Some(rtts) = state.p2p.lock().await.peer_rtts() {
                    if let Ok(mut map) = rtts.lock() {
                        map.insert(sender_id.clone(), rtt.min(MAX_REPORTED_RTT_MS));
                    }
                }
            }
            let host_send_ms = host_now_ms(&state, true).await.unwrap_or(host_recv_ms);

            broadcast_gossip(
                &state,
                &GossipMessage::ClockPong {
                    target_id: sender_id,
                    seq,
                    client_send_ms,
                    host_recv_ms,
                    host_send_ms,
                },
            )
            .await;
        }

        GossipMessage::ClockPong {
            target_id,
            client_send_ms,
            host_recv_ms,
            host_send_ms,
            ..
        } => {
            let local_id = state.room.lock().await.state().local_peer_id.clone();
            if target_id != local_id {
                return;
            }
            let clock = state.p2p.lock().await.clock();
            let mut first_sample = false;
            if let Some(clock) = clock {
                if let Ok(mut clk) = clock.lock() {
                    first_sample = !clk.has_samples();
                    let recv_ms = clk.local_now_ms();
                    let sample =
                        clk.record_pong(client_send_ms, host_recv_ms, host_send_ms, recv_ms);
                    tracing::debug!(
                        "ClockPong calibré : rtt={}ms, offset={}ms",
                        sample.rtt_ms,
                        sample.offset_ms
                    );
                }
            }
            if first_sample {
                // Arrivée en plein morceau : la vraie position n'est connue qu'à partir d'ici.
                let snapshot = state.room.lock().await.state().clone();
                emit_room_state(app, &snapshot).await;
            }
        }
    }
}

/// Boucle Heartbeat Sync côté hôte (toutes les 5 secondes).
pub fn spawn_host_heartbeat_loop(app: AppHandle) -> tauri::async_runtime::JoinHandle<()> {
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(5));
        loop {
            interval.tick().await;
            let state = app.state::<AppState>();
            let active_id = {
                let room = state.room.lock().await;
                let rs = room.state();
                if !rs.is_host || rs.playback.status != PlaybackStatus::Playing {
                    None
                } else {
                    rs.playback.current_track.as_ref().map(|t| t.id)
                }
            };
            let Some(track_id) = active_id else {
                continue;
            };

            let Some(clock) = state.p2p.lock().await.clock() else {
                continue;
            };
            let (position_ms, host_now_ms) = {
                let audio = state.audio.lock().await;
                // Rien à annoncer tant que l'hôte ne joue pas réellement ce morceau.
                if !audio.is_playing() || !state.tracker().is_loaded(track_id) {
                    continue;
                }
                let now = clock.lock().map(|clk| clk.local_now_ms()).unwrap_or(0);
                (audio.position_ms(), now)
            };

            broadcast_gossip(
                &state,
                &GossipMessage::Heartbeat {
                    track_id,
                    position_ms,
                    host_now_ms,
                    is_playing: true,
                },
            )
            .await;
        }
    })
}

/// Recalibrage périodique de l'horloge côté invité (la première mesure part dès la connexion).
pub fn spawn_guest_clock_sync_loop(app: AppHandle) -> tauri::async_runtime::JoinHandle<()> {
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(15));
        loop {
            interval.tick().await;
            if !is_local_host(&app.state::<AppState>()).await {
                send_clock_ping(&app).await;
            }
        }
    })
}

/// 5 échanges rapides pour isoler l'aller-retour minimal, puis l'annonce à l'hôte.
fn spawn_clock_calibration(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        for _ in 0..6 {
            send_clock_ping(&app).await;
            tokio::time::sleep(Duration::from_millis(180)).await;
        }
    });
}

async fn send_clock_ping(app: &AppHandle) {
    let state = app.state::<AppState>();
    let local_id = state.room.lock().await.state().local_peer_id.clone();
    let ping_info = state.p2p.lock().await.clock().and_then(|c| {
        c.lock().ok().map(|mut clk| {
            let rtt = clk.best_sample().map(|s| s.rtt_ms);
            (clk.next_ping_seq(), clk.local_now_ms(), rtt)
        })
    });
    if let Some((seq, client_send_ms, rtt_ms)) = ping_info {
        broadcast_gossip(
            &state,
            &GossipMessage::ClockPing {
                sender_id: local_id,
                seq,
                client_send_ms,
                rtt_ms,
            },
        )
        .await;
    }
}
