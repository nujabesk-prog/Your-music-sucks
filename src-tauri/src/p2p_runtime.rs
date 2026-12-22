//! Orchestration réseau P2P temps réel :
//! - Boucle de réception `iroh-gossip` (chat, `StateSync`, votes, déconnexions)
//! - Calibrage horloge monotone (`ClockPing`/`ClockPong` sur `Instant`)
//! - Ready Check avec timeout de 5 secondes et démarrage planifié
//! - Heartbeat Sync toutes les 5 secondes avec recalage silencieux (> 100 ms)

use std::str::FromStr;
use std::time::Duration;

use futures_lite::StreamExt;
use iroh::EndpointId;
use iroh_gossip::{Event, GossipReceiver};
use tauri::{AppHandle, Emitter, Manager};
use uuid::Uuid;

use crate::audio::compute_normalization_gain;
use crate::commands::{
    emit_system_chat, AppState, ChatEntry, ChatEntryKind, EVENT_AUTH_REJECTED,
    EVENT_CHAT_MESSAGE, EVENT_P2P_STATUS, EVENT_ROOM_STATE, EVENT_ROOM_TICKET,
};
use crate::p2p::P2pStatus;
use crate::p2p_directory::spawn_public_room_announcer;
use crate::p2p_sync::compute_heartbeat_correction;
use crate::room::{DisconnectOutcome, GossipMessage, PlaybackStatus, RoomManager, RoomState, SkipOutcome, Track};
use crate::storage::{enforce_lru_cache_limit, BLOB_CACHE_MAX_BYTES};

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

/// Planifie le démarrage audio local à l'instant exact correspondant à `host_start_at_ms`.
pub fn schedule_local_play(app: AppHandle, host_start_at_ms: u64, seek_pos_ms: Option<u64>) {
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let delay = {
            let p2p = state.p2p.lock().await;
            let is_host = state.room.lock().await.state().is_host;
            p2p.clock()
                .and_then(|c| {
                    c.lock().ok().map(|clk| {
                        if is_host {
                            let now = clk.local_now_ms();
                            if host_start_at_ms > now {
                                Duration::from_millis(host_start_at_ms - now)
                            } else {
                                Duration::ZERO
                            }
                        } else {
                            clk.delay_until_host_time(host_start_at_ms)
                        }
                    })
                })
                .unwrap_or(Duration::ZERO)
        };

        if !delay.is_zero() {
            tokio::time::sleep(delay).await;
        }
        let audio = state.audio.lock().await;
        if let Some(pos) = seek_pos_ms {
            audio.seek(pos);
        }
        audio.play();
    });
}

/// Déclenche le démarrage synchronisé côté hôte si le morceau `track_id` est encore en `Buffering`.
pub async fn host_maybe_launch_track(app: &AppHandle, track_id: Uuid, force_timeout: bool) {
    let state = app.state::<AppState>();
    let should_start = {
        let room = state.room.lock().await;
        let rs = room.state();
        let matches_track = rs
            .playback
            .current_track
            .as_ref()
            .is_some_and(|t| t.id == track_id);
        rs.is_host
            && matches_track
            && rs.playback.status == PlaybackStatus::Buffering
            && (force_timeout || rs.all_peers_ready())
    };

    if !should_start {
        return;
    }

    let host_start_at_ms = host_scheduled_start_ms(&state).await;
    let snapshot = {
        let mut room = state.room.lock().await;
        room.start_playback(track_id, host_start_at_ms, 0);
        room.state().clone()
    };

    let _ = app.emit(EVENT_ROOM_STATE, &snapshot);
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
        let next_track = {
            let room = state.room.lock().await;
            room.state().queue.front().cloned()
        };
        let Some(track) = next_track else {
            return;
        };
        let Some(ref hash_str) = track.blob_hash else {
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

        let cache_dir = state.storage.blobs_cache_dir();
        let ext = track.file_ext.as_deref().unwrap_or("bin");
        let dest = cache_dir.join(format!("{}.{ext}", track.id));

        let mut providers = Vec::new();
        if let Ok(ep) = EndpointId::from_str(&track.added_by) {
            providers.push(ep);
        }
        if let Some(host_ep) = state.p2p.lock().await.host_endpoint_id() {
            if !providers.contains(&host_ep) {
                providers.push(host_ep);
            }
        }

        match state
            .p2p
            .lock()
            .await
            .download_blob_to_file(hash_str, providers, &dest)
            .await
        {
            Ok(path) => {
                tracing::debug!("Prefetch terminé pour queue[0] : {}", track.title);
                state.track_files.lock().await.insert(track.id, path);
                let _ = enforce_lru_cache_limit(&cache_dir, BLOB_CACHE_MAX_BYTES);
            }
            Err(err) => {
                tracing::debug!("Prefetch queue[0] ignoré ({}): {err}", track.title);
            }
        }
    });
}

/// Prépare un morceau actif (téléchargement `iroh-blobs` si nécessaire, chargement en pause
/// dans `AudioManager`, envoi de `ReadyForTrack`, et timeout 5s côté hôte).
pub fn prepare_track_for_playback(app: AppHandle, track: Track) {
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let track_id = track.id;

        // 1. Vérifie si le fichier existe déjà localement, sinon télécharge via iroh-blobs
        let existing = state.track_files.lock().await.get(&track_id).cloned();
        let file_path = match existing {
            Some(p) if p.is_file() => Some(p),
            _ => {
                if let Some(ref hash_str) = track.blob_hash {
                    let cache_dir = state.storage.blobs_cache_dir();
                    let ext = track.file_ext.as_deref().unwrap_or("bin");
                    let dest = cache_dir.join(format!("{track_id}.{ext}"));

                    let mut providers = Vec::new();
                    if let Ok(ep) = EndpointId::from_str(&track.added_by) {
                        providers.push(ep);
                    }
                    if let Some(host_ep) = state.p2p.lock().await.host_endpoint_id() {
                        if !providers.contains(&host_ep) {
                            providers.push(host_ep);
                        }
                    }

                    let res = state
                        .p2p
                        .lock()
                        .await
                        .download_blob_to_file(hash_str, providers, &dest)
                        .await;
                    match res {
                        Ok(path) => {
                            state.track_files.lock().await.insert(track_id, path.clone());
                            let _ = enforce_lru_cache_limit(&cache_dir, BLOB_CACHE_MAX_BYTES);
                            Some(path)
                        }
                        Err(err) => {
                            tracing::error!("Téléchargement blob échoué pour {track_id}: {err}");
                            emit_system_chat(
                                &app,
                                ChatEntryKind::System,
                                format!("Impossible de récupérer le fichier audio : {err}"),
                                None,
                            );
                            None
                        }
                    }
                } else {
                    None
                }
            }
        };

        // 2. Applique la normalisation audio et prépare le décodeur Symphonia en pause
        let norm_enabled = state.storage.load_settings().audio_normalization;
        let norm_gain = compute_normalization_gain(norm_enabled, &track.source);
        if let Some(path) = file_path {
            let audio = state.audio.lock().await;
            audio.set_normalization_gain(norm_gain);
            audio.load_file(path, false, 0);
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
            },
        )
        .await;

        if is_host {
            // Vérifie immédiatement (cas hôte seul ou tous déjà prêts)
            host_maybe_launch_track(&app, track_id, false).await;

            // Timeout de sécurité de 5 secondes pour le Ready Check
            let timeout_app = app.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_secs(5)).await;
                host_maybe_launch_track(&timeout_app, track_id, true).await;
            });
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
                }
                Event::NeighborDown(peer_id) => {
                    handle_disconnect(&app, peer_id.to_string()).await;
                }
                Event::Lagged => {
                    tracing::warn!("File de réception iroh-gossip saturée (Event::Lagged)");
                }
                Event::Received(msg) => {
                    match serde_json::from_slice::<GossipMessage>(&msg.content) {
                        Ok(gossip_msg) => handle_gossip_message(&app, gossip_msg).await,
                        Err(err) => tracing::warn!("Message gossip invalide ignoré: {err}"),
                    }
                }
                _ => {}
            }
        }
    })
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
                state.audio.lock().await.stop();
            }
            new_host
        }
    };

    // Host Failover : met à jour le nouvel hôte et démarre les boucles hôte si nous sommes élus.
    if let Some(elected) = new_host_info {
        if let Ok(ep_id) = EndpointId::from_str(&elected.id) {
            state.p2p.lock().await.set_host_endpoint_id(ep_id);
        }
        emit_system_chat(
            app,
            ChatEntryKind::System,
            format!("Migration d'hôte : {} reprend le contrôle du salon.", elected.name),
            None,
        );
        if is_host {
            let hb = spawn_host_heartbeat_loop(app.clone());
            let mut p2p = state.p2p.lock().await;
            p2p.register_task(hb);
            if snapshot.is_public {
                let ann = spawn_public_room_announcer(app.clone());
                p2p.register_task(ann);
            }
        }
    }

    let _ = app.emit(EVENT_ROOM_STATE, &snapshot);
    if is_host {
        broadcast_gossip(&state, &GossipMessage::StateSync { state: snapshot }).await;
    }
}

async fn handle_gossip_message(app: &AppHandle, msg: GossipMessage) {
    let state = app.state::<AppState>();

    match msg {
        GossipMessage::PeerHello {
            peer,
            password_hash,
        } => {
            let (is_host, auth_ok, snapshot) = {
                let mut room = state.room.lock().await;
                let host = room.state().is_host;
                if host && !room.verify_peer_password(password_hash.as_deref()) {
                    (true, false, room.state().clone())
                } else {
                    room.upsert_peer(peer.clone());
                    (host, true, room.state().clone())
                }
            };

            if is_host && !auth_ok {
                broadcast_gossip(
                    &state,
                    &GossipMessage::AuthRejected {
                        target_id: peer.id,
                        reason: "Mot de passe du salon privé incorrect.".to_string(),
                    },
                )
                .await;
                return;
            }

            let _ = app.emit(EVENT_ROOM_STATE, &snapshot);
            emit_system_chat(
                app,
                ChatEntryKind::System,
                format!("{} a rejoint le salon.", peer.name),
                None,
            );
            if is_host {
                broadcast_gossip(&state, &GossipMessage::StateSync { state: snapshot }).await;
            }
        }

        GossipMessage::AuthRejected { target_id, reason } => {
            let local_id = state.room.lock().await.state().local_peer_id.clone();
            if target_id != local_id {
                return;
            }
            state.audio.lock().await.stop();
            state.p2p.lock().await.shutdown().await;
            *state.room.lock().await = RoomManager::new();
            *state.ticket.lock().await = None;
            let _ = app.emit(EVENT_ROOM_STATE, RoomState::default());
            let _ = app.emit(EVENT_ROOM_TICKET, Option::<String>::None);
            let _ = app.emit(EVENT_P2P_STATUS, P2pStatus::Disconnected);
            let _ = app.emit(EVENT_AUTH_REJECTED, reason);
        }

        GossipMessage::PeerGoodbye { peer_id } => {
            handle_disconnect(app, peer_id).await;
        }

        GossipMessage::StateSync { state: remote } => {
            let active_track = {
                let mut room = state.room.lock().await;
                if room.state().is_host {
                    return;
                }
                room.apply_state_sync(remote);
                room.state().playback.current_track.clone()
            };
            let snapshot = state.room.lock().await.state().clone();
            let _ = app.emit(EVENT_ROOM_STATE, &snapshot);

            if let Some(track) = active_track {
                let has_file = state.track_files.lock().await.contains_key(&track.id);
                if !has_file {
                    prepare_track_for_playback(app.clone(), track);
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
            let is_host = state.room.lock().await.state().is_host;
            if !is_host {
                return;
            }
            let app_clone = app.clone();
            tauri::async_runtime::spawn(async move {
                let st = app_clone.state::<AppState>();
                match st.media.resolve_and_download(&query).await {
                    Ok(resolved) => {
                        let blob_hash = st.p2p.lock().await.share_file(&resolved.file_path).await.ok();
                        let track = Track {
                            id: Uuid::new_v4(),
                            title: resolved.title,
                            artist: resolved.artist,
                            duration_ms: resolved.duration_ms,
                            source: resolved.source,
                            quality: resolved.quality,
                            cover_url: resolved.cover_url,
                            blob_hash,
                            file_ext: resolved.file_ext,
                            added_by: requester_id,
                            added_by_name: requester_name,
                        };
                        st.track_files
                            .lock()
                            .await
                            .insert(track.id, resolved.file_path);

                        let (became_active, snapshot) = {
                            let mut room = st.room.lock().await;
                            let active = room.enqueue_track(track.clone());
                            (active, room.state().clone())
                        };
                        let _ = app_clone.emit(EVENT_ROOM_STATE, &snapshot);
                        broadcast_gossip(&st, &GossipMessage::TrackAdded { track: track.clone() })
                            .await;
                        broadcast_gossip(&st, &GossipMessage::StateSync { state: snapshot }).await;
                        if became_active {
                            prepare_track_for_playback(app_clone, track);
                        }
                    }
                    Err(err) => {
                        emit_system_chat(
                            &app_clone,
                            ChatEntryKind::System,
                            format!("Échec résolution « {query} » : {err}"),
                            None,
                        );
                    }
                }
            });
        }

        GossipMessage::TrackAdded { track } => {
            let badge = track.quality.badge_label(&track.source);
            let summary = format!("{} — {}", track.title, track.artist);
            let added_by = track.added_by_name.clone();
            let (became_active, snapshot) = {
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
                let active = room.enqueue_track(track.clone());
                (active, room.state().clone())
            };
            let _ = app.emit(EVENT_ROOM_STATE, &snapshot);
            emit_system_chat(
                app,
                ChatEntryKind::TrackAdded,
                format!("Ajouté : {summary}"),
                Some(format!("{badge} · par {added_by}")),
            );
            if became_active {
                prepare_track_for_playback(app.clone(), track);
            } else {
                prefetch_next_queued_track(app.clone());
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
            let _ = app.emit(EVENT_ROOM_STATE, &snapshot);
            match outcome {
                SkipOutcome::OwnerSkip {
                    skipped_track,
                    next_track,
                } => {
                    emit_system_chat(
                        app,
                        ChatEntryKind::VoteSkip,
                        format!("Morceau passé par son auteur : {}", skipped_track.title),
                        None,
                    );
                    if let Some(next) = next_track {
                        prepare_track_for_playback(app.clone(), next);
                    } else {
                        state.audio.lock().await.stop();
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
                        state.audio.lock().await.stop();
                    }
                }
                _ => {}
            }
        }

        GossipMessage::Pause { position_ms, .. } => {
            state.audio.lock().await.pause();
            let snapshot = {
                let mut room = state.room.lock().await;
                room.pause(position_ms);
                room.state().clone()
            };
            let _ = app.emit(EVENT_ROOM_STATE, &snapshot);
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
                room.resume(position_ms, host_start_at_ms);
                room.state().clone()
            };
            let _ = app.emit(EVENT_ROOM_STATE, &snapshot);
            schedule_local_play(app.clone(), host_start_at_ms, Some(position_ms));
        }

        GossipMessage::ReadyForTrack { peer_id, track_id } => {
            let is_host = {
                let mut room = state.room.lock().await;
                room.mark_peer_ready(&peer_id, track_id);
                room.state().is_host
            };
            if is_host {
                host_maybe_launch_track(app, track_id, false).await;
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
            let _ = app.emit(EVENT_ROOM_STATE, &snapshot);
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
            host_now_ms,
            is_playing,
        } => {
            let (is_host, matches_active) = {
                let room = state.room.lock().await;
                let rs = room.state();
                (
                    rs.is_host,
                    rs.playback
                        .current_track
                        .as_ref()
                        .is_some_and(|t| t.id == track_id),
                )
            };
            if is_host || !matches_active || !is_playing {
                return;
            }

            let est_host_now = state
                .p2p
                .lock()
                .await
                .clock()
                .and_then(|c| c.lock().ok().map(|clk| clk.estimated_host_now_ms()))
                .unwrap_or(host_now_ms);
            let elapsed_since_hb = est_host_now.saturating_sub(host_now_ms);
            let expected_pos = position_ms.saturating_add(elapsed_since_hb);

            let audio = state.audio.lock().await;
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
        } => {
            let is_host = state.room.lock().await.state().is_host;
            if !is_host {
                return;
            }
            let host_recv_ms = state
                .p2p
                .lock()
                .await
                .clock()
                .and_then(|c| c.lock().ok().map(|clk| clk.local_now_ms()))
                .unwrap_or(0);
            let host_send_ms = state
                .p2p
                .lock()
                .await
                .clock()
                .and_then(|c| c.lock().ok().map(|clk| clk.local_now_ms()))
                .unwrap_or(host_recv_ms);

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
            let p2p = state.p2p.lock().await;
            if let Some(clock) = p2p.clock() {
                if let Ok(mut clk) = clock.lock() {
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

            let position_ms = state.audio.lock().await.position_ms();
            let host_now_ms = state
                .p2p
                .lock()
                .await
                .clock()
                .and_then(|c| c.lock().ok().map(|clk| clk.local_now_ms()))
                .unwrap_or(0);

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

/// Boucle de calibrage horloge monotone côté invité (5 pings initiaux + rafraîchissement périodique).
pub fn spawn_guest_clock_sync_loop(app: AppHandle) -> tauri::async_runtime::JoinHandle<()> {
    tauri::async_runtime::spawn(async move {
        // 5 échanges rapides à la connexion pour isoler le RTT minimal
        for _ in 0..5 {
            send_clock_ping(&app).await;
            tokio::time::sleep(Duration::from_millis(180)).await;
        }
        // Recalibrage périodique toutes les 30 secondes
        let mut interval = tokio::time::interval(Duration::from_secs(30));
        loop {
            interval.tick().await;
            send_clock_ping(&app).await;
        }
    })
}

async fn send_clock_ping(app: &AppHandle) {
    let state = app.state::<AppState>();
    let local_id = state.room.lock().await.state().local_peer_id.clone();
    let ping_info = state.p2p.lock().await.clock().and_then(|c| {
        c.lock()
            .ok()
            .map(|mut clk| (clk.next_ping_seq(), clk.local_now_ms()))
    });
    if let Some((seq, client_send_ms)) = ping_info {
        broadcast_gossip(
            &state,
            &GossipMessage::ClockPing {
                sender_id: local_id,
                seq,
                client_send_ms,
            },
        )
        .await;
    }
}
