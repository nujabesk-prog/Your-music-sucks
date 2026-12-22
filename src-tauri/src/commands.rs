//! Frontière Tauri — Commandes `#[tauri::command]` et émission d'événements backend -> frontend.

use std::collections::HashMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};
use uuid::Uuid;

use crate::audio::{compute_normalization_gain, probe_audio_metadata, AudioDeviceInfo, AudioManager};
use crate::media_keys::MediaKeysManager;
use crate::p2p::{P2pManager, P2pStatus};
use crate::p2p_directory::{spawn_public_room_announcer, PublicDirectoryListener};
use crate::p2p_runtime::{
    broadcast_gossip, prefetch_next_queued_track, prepare_track_for_playback, schedule_local_play,
    spawn_gossip_loop, spawn_guest_clock_sync_loop, spawn_host_heartbeat_loop,
};
use crate::p2p_sync::PublicRoomAnnouncement;
use crate::room::{
    hash_room_password, GossipMessage, PeerInfo, PlaybackStatus, RoomManager, RoomState,
    SkipOutcome, Track, TrackSource,
};
use crate::storage::{
    enforce_lru_cache_limit, now_unix_secs, FavoriteTrack, SavedChannel, StorageManager,
    UserSettings, BLOB_CACHE_MAX_BYTES,
};
use crate::ytdlp::{MediaResolver, YtDlpStatus};

pub const EVENT_ROOM_STATE: &str = "room:state-updated";
pub const EVENT_ROOM_TICKET: &str = "room:ticket-updated";
pub const EVENT_P2P_STATUS: &str = "p2p:status-updated";
pub const EVENT_CHAT_MESSAGE: &str = "chat:message";
pub const EVENT_AUTH_REJECTED: &str = "room:auth-rejected";

/// État applicatif partagé injecté dans Tauri (`tauri::State`).
#[derive(Default)]
pub struct AppState {
    pub room: tokio::sync::Mutex<RoomManager>,
    pub p2p: tokio::sync::Mutex<P2pManager>,
    pub directory: tokio::sync::Mutex<PublicDirectoryListener>,
    pub audio: tokio::sync::Mutex<AudioManager>,
    pub media: MediaResolver,
    pub media_keys: MediaKeysManager,
    pub storage: StorageManager,
    pub ticket: tokio::sync::Mutex<Option<String>>,
    /// Associe chaque `TrackId` à son chemin local sur disque (local, cache yt-dlp ou blob Iroh).
    pub track_files: tokio::sync::Mutex<HashMap<Uuid, PathBuf>>,
}

impl AppState {
    pub fn new(storage: StorageManager, media_keys: MediaKeysManager) -> Self {
        Self {
            storage,
            media_keys,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackendHealth {
    pub app_version: String,
    pub p2p_status: P2pStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatEntryKind {
    User,
    Command,
    System,
    TrackAdded,
    VoteSkip,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatEntry {
    pub id: Uuid,
    pub kind: ChatEntryKind,
    pub sender_name: String,
    pub content: String,
    pub meta: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoomSessionSnapshot {
    pub state: RoomState,
    pub ticket: Option<String>,
    pub p2p_status: P2pStatus,
}

pub fn emit_system_chat(
    app: &AppHandle,
    kind: ChatEntryKind,
    content: String,
    meta: Option<String>,
) {
    let entry = ChatEntry {
        id: Uuid::new_v4(),
        kind,
        sender_name: "Système".to_string(),
        content,
        meta,
    };
    let _ = app.emit(EVENT_CHAT_MESSAGE, entry);
}

async fn local_peer_identity(state: &AppState) -> (String, String, bool) {
    let room = state.room.lock().await;
    let rs = room.state();
    let id = rs.local_peer_id.clone();
    let name = rs
        .peers
        .get(&id)
        .map(|p| p.name.clone())
        .unwrap_or_else(|| "Vous".to_string());
    (id, name, rs.is_host)
}

async fn host_scheduled_now_plus(state: &AppState, margin_ms: u64) -> u64 {
    state
        .p2p
        .lock()
        .await
        .clock()
        .and_then(|c| c.lock().ok().map(|clk| clk.local_now_ms().saturating_add(margin_ms)))
        .unwrap_or(margin_ms)
}

async fn enqueue_and_broadcast_track(
    track: Track,
    file_path: PathBuf,
    app: &AppHandle,
    state: &AppState,
) {
    let track_id = track.id;
    let badge = track.quality.badge_label(&track.source);
    let summary = format!("{} — {}", track.title, track.artist);
    let added_by = track.added_by_name.clone();

    state.track_files.lock().await.insert(track_id, file_path);

    let (became_active, is_host, snapshot) = {
        let mut room = state.room.lock().await;
        let active = room.enqueue_track(track.clone());
        (active, room.state().is_host, room.state().clone())
    };

    let _ = app.emit(EVENT_ROOM_STATE, &snapshot);
    emit_system_chat(
        app,
        ChatEntryKind::TrackAdded,
        format!("Ajouté : {summary}"),
        Some(format!("{badge} · par {added_by}")),
    );

    broadcast_gossip(state, &GossipMessage::TrackAdded { track: track.clone() }).await;
    if is_host {
        broadcast_gossip(state, &GossipMessage::StateSync { state: snapshot }).await;
    }

    if became_active {
        prepare_track_for_playback(app.clone(), track);
    } else {
        prefetch_next_queued_track(app.clone());
    }
}

#[tauri::command]
pub async fn get_backend_health(state: State<'_, AppState>) -> Result<BackendHealth, String> {
    let p2p_status = state.p2p.lock().await.status();
    Ok(BackendHealth {
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        p2p_status,
    })
}

#[tauri::command]
pub async fn get_ytdlp_status(state: State<'_, AppState>) -> Result<YtDlpStatus, String> {
    Ok(state.media.check_availability().await)
}

#[tauri::command]
pub async fn list_audio_devices(
    state: State<'_, AppState>,
) -> Result<Vec<AudioDeviceInfo>, String> {
    let audio = state.audio.lock().await;
    Ok(audio.list_devices())
}

#[tauri::command]
pub async fn select_audio_device(
    device_id: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let mut audio = state.audio.lock().await;
    audio.select_device(device_id);
    Ok(())
}

#[tauri::command]
pub async fn set_volume(volume: f32, state: State<'_, AppState>) -> Result<f32, String> {
    let mut audio = state.audio.lock().await;
    audio.set_volume(volume);
    Ok(audio.volume())
}

#[tauri::command]
pub async fn create_room(
    room_name: String,
    username: String,
    is_public: Option<bool>,
    password: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<RoomSessionSnapshot, String> {
    let trimmed_room = room_name.trim();
    let trimmed_user = username.trim();
    if trimmed_room.is_empty() || trimmed_user.is_empty() {
        return Err("Le nom du salon et le pseudo sont requis.".to_string());
    }

    let is_public = is_public.unwrap_or(false);
    let clean_password = password
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty());
    let requires_password = !is_public && clean_password.is_some();

    state.audio.lock().await.stop();
    state.track_files.lock().await.clear();

    let settings = state.storage.load_settings();
    let secret_key = state
        .storage
        .load_or_create_secret_key()
        .map_err(|e| format!("{e:#}"))?;

    let (host_id, topic_id, ticket, gossip_rx) = state
        .p2p
        .lock()
        .await
        .start_host(
            trimmed_room,
            secret_key,
            settings.privacy_relay_only,
            is_public,
            requires_password,
        )
        .await
        .map_err(|e| format!("{e:#}"))?;

    let password_hash = if requires_password {
        clean_password.map(|pw| hash_room_password(&topic_id.to_string(), &pw))
    } else {
        None
    };

    let _ = state.storage.upsert_channel(SavedChannel {
        id: topic_id.to_string(),
        name: trimmed_room.to_string(),
        topic_id: topic_id.to_string(),
        ticket: ticket.clone(),
        is_host: true,
        is_public,
        last_joined_at: now_unix_secs(),
        saved_queue: Vec::new(),
    });

    let manager = RoomManager::create_room_with_options(
        trimmed_room.to_string(),
        host_id.to_string(),
        trimmed_user.to_string(),
        is_public,
        password_hash,
    );
    let snapshot_state = manager.state().clone();
    *state.room.lock().await = manager;
    *state.ticket.lock().await = Some(ticket.clone());

    let gossip_task = spawn_gossip_loop(app.clone(), gossip_rx);
    let hb_task = spawn_host_heartbeat_loop(app.clone());
    {
        let mut p2p = state.p2p.lock().await;
        p2p.register_task(gossip_task);
        p2p.register_task(hb_task);
        if is_public {
            let ann_task = spawn_public_room_announcer(app.clone());
            p2p.register_task(ann_task);
        }
    }

    let p2p_status = state.p2p.lock().await.status();
    let _ = app.emit(EVENT_ROOM_STATE, &snapshot_state);
    let _ = app.emit(EVENT_ROOM_TICKET, Some(ticket.clone()));
    let _ = app.emit(EVENT_P2P_STATUS, p2p_status);
    let visibility = if is_public {
        "Public (annuaire Iroh)"
    } else if requires_password {
        "Privé (protégé par mot de passe)"
    } else {
        "Privé"
    };
    emit_system_chat(
        &app,
        ChatEntryKind::System,
        format!("Salon « {trimmed_room} » ouvert — {visibility}."),
        Some("Copiez le ticket en haut à gauche pour inviter vos amis.".to_string()),
    );

    Ok(RoomSessionSnapshot {
        state: snapshot_state,
        ticket: Some(ticket),
        p2p_status,
    })
}

#[tauri::command]
pub async fn join_room(
    ticket: String,
    username: String,
    password: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<RoomSessionSnapshot, String> {
    let trimmed_ticket = ticket.trim();
    let trimmed_user = username.trim();
    if trimmed_ticket.is_empty() || trimmed_user.is_empty() {
        return Err("Le ticket de salon et le pseudo sont requis.".to_string());
    }

    state.audio.lock().await.stop();
    state.track_files.lock().await.clear();

    let settings = state.storage.load_settings();
    let secret_key = state
        .storage
        .load_or_create_secret_key()
        .map_err(|e| format!("{e:#}"))?;

    let (local_id, parsed_ticket, gossip_rx) = state
        .p2p
        .lock()
        .await
        .join_with_ticket(trimmed_ticket, secret_key, settings.privacy_relay_only)
        .await
        .map_err(|e| format!("{e:#}"))?;

    let topic_hex = parsed_ticket.topic_id().to_string();
    let password_hash = password
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .map(|pw| hash_room_password(&topic_hex, &pw));

    let _ = state.storage.upsert_channel(SavedChannel {
        id: topic_hex,
        name: parsed_ticket.room_name.clone(),
        topic_id: parsed_ticket.topic_id().to_string(),
        ticket: trimmed_ticket.to_string(),
        is_host: false,
        is_public: parsed_ticket.is_public,
        last_joined_at: now_unix_secs(),
        saved_queue: Vec::new(),
    });

    let mut manager = RoomManager::join_room(local_id.to_string());
    let local_peer = PeerInfo {
        id: local_id.to_string(),
        name: trimmed_user.to_string(),
        is_host: false,
    };
    manager.upsert_peer(local_peer.clone());
    let mut initial_state = manager.state().clone();
    initial_state.room_name = parsed_ticket.room_name.clone();
    initial_state.host_id = parsed_ticket.host_id.clone();
    initial_state.is_public = parsed_ticket.is_public;
    initial_state.requires_password = parsed_ticket.requires_password;
    manager.apply_state_sync(initial_state);

    let snapshot_state = manager.state().clone();
    *state.room.lock().await = manager;
    *state.ticket.lock().await = Some(trimmed_ticket.to_string());

    let gossip_task = spawn_gossip_loop(app.clone(), gossip_rx);
    let clock_task = spawn_guest_clock_sync_loop(app.clone());
    {
        let mut p2p = state.p2p.lock().await;
        p2p.register_task(gossip_task);
        p2p.register_task(clock_task);
    }

    broadcast_gossip(
        &state,
        &GossipMessage::PeerHello {
            peer: local_peer,
            password_hash,
        },
    )
    .await;

    let p2p_status = state.p2p.lock().await.status();
    let _ = app.emit(EVENT_ROOM_STATE, &snapshot_state);
    let _ = app.emit(EVENT_ROOM_TICKET, Some(trimmed_ticket.to_string()));
    let _ = app.emit(EVENT_P2P_STATUS, p2p_status);
    emit_system_chat(
        &app,
        ChatEntryKind::System,
        format!("Connexion au salon « {} » via Iroh P2P…", parsed_ticket.room_name),
        None,
    );

    Ok(RoomSessionSnapshot {
        state: snapshot_state,
        ticket: Some(trimmed_ticket.to_string()),
        p2p_status,
    })
}

#[tauri::command]
pub async fn leave_room(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let local_id = state.room.lock().await.state().local_peer_id.clone();
    if !local_id.is_empty() {
        broadcast_gossip(&state, &GossipMessage::PeerGoodbye { peer_id: local_id }).await;
    }

    state.audio.lock().await.stop();
    state.media_keys.sync_state(None, PlaybackStatus::Idle, 0);
    state.p2p.lock().await.shutdown().await;
    *state.room.lock().await = RoomManager::new();
    *state.ticket.lock().await = None;
    state.track_files.lock().await.clear();

    let _ = app.emit(EVENT_ROOM_STATE, RoomState::default());
    let _ = app.emit(EVENT_ROOM_TICKET, Option::<String>::None);
    let _ = app.emit(EVENT_P2P_STATUS, P2pStatus::Disconnected);
    Ok(())
}

#[tauri::command]
pub async fn send_chat_message(
    content: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return Ok(());
    }

    let (sender_id, sender_name, _) = local_peer_identity(&state).await;
    let id = Uuid::new_v4();
    let is_command = trimmed.starts_with('!') || trimmed.starts_with("m!");
    let entry = ChatEntry {
        id,
        kind: if is_command {
            ChatEntryKind::Command
        } else {
            ChatEntryKind::User
        },
        sender_name: sender_name.clone(),
        content: trimmed.to_string(),
        meta: None,
    };
    let _ = app.emit(EVENT_CHAT_MESSAGE, entry);

    broadcast_gossip(
        &state,
        &GossipMessage::Chat {
            id,
            sender_id,
            sender_name,
            content: trimmed.to_string(),
        },
    )
    .await;
    Ok(())
}

#[tauri::command]
pub async fn request_play(
    query: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let trimmed = query.trim().to_string();
    if trimmed.is_empty() {
        return Err("Indiquez une URL ou un titre à rechercher.".to_string());
    }

    let (requester_id, requester_name, is_host) = local_peer_identity(&state).await;

    // Distribution unifiée : un invité délègue le téléchargement yt-dlp à l'hôte
    if !is_host {
        emit_system_chat(
            &app,
            ChatEntryKind::System,
            format!("Demande envoyée à l'hôte : {trimmed}…"),
            None,
        );
        broadcast_gossip(
            &state,
            &GossipMessage::PlayRequest {
                requester_id,
                requester_name,
                query: trimmed,
            },
        )
        .await;
        return Ok(());
    }

    emit_system_chat(
        &app,
        ChatEntryKind::System,
        format!("Résolution média (hôte) : {trimmed}…"),
        None,
    );

    let resolved = state
        .media
        .resolve_and_download(&trimmed)
        .await
        .map_err(|e| format!("{e:#}"))?;
    let _ = enforce_lru_cache_limit(state.media.cache_dir(), BLOB_CACHE_MAX_BYTES);

    let blob_hash = state
        .p2p
        .lock()
        .await
        .share_file(&resolved.file_path)
        .await
        .ok();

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

    enqueue_and_broadcast_track(track, resolved.file_path, &app, &state).await;
    Ok(())
}

#[tauri::command]
pub async fn add_local_file(
    path: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let file_path = PathBuf::from(path.trim());
    if !file_path.is_file() {
        return Err(format!("Fichier introuvable : {}", file_path.display()));
    }

    let probe_path = file_path.clone();
    let probed = tokio::task::spawn_blocking(move || probe_audio_metadata(&probe_path))
        .await
        .map_err(|e| format!("Erreur thread probing: {e}"))?
        .map_err(|e| format!("{e:#}"))?;

    let blob_hash = state.p2p.lock().await.share_file(&file_path).await.ok();
    let (added_by, added_by_name, _) = local_peer_identity(&state).await;

    let track = Track {
        id: Uuid::new_v4(),
        title: probed.title,
        artist: probed.artist,
        duration_ms: probed.duration_ms,
        source: TrackSource::LocalFile,
        quality: probed.quality,
        cover_url: None,
        blob_hash,
        file_ext: probed.file_ext,
        added_by,
        added_by_name,
    };

    enqueue_and_broadcast_track(track, file_path, &app, &state).await;
    Ok(())
}

#[tauri::command]
pub async fn toggle_play_pause(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let status = state.room.lock().await.state().playback.status;
    match status {
        PlaybackStatus::Playing => pause_playback(app, state).await,
        PlaybackStatus::Paused | PlaybackStatus::Buffering => resume_playback(app, state).await,
        PlaybackStatus::Idle => Ok(()),
    }
}

#[tauri::command]
pub async fn pause_playback(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let (requester_id, _, _) = local_peer_identity(&state).await;
    let current_pos = state.audio.lock().await.position_ms();
    state.audio.lock().await.pause();

    let updated = {
        let mut room = state.room.lock().await;
        room.pause(current_pos).then(|| room.state().clone())
    };
    if let Some(rs) = updated {
        let _ = app.emit(EVENT_ROOM_STATE, &rs);
        state.media_keys.sync_state(
            rs.playback.current_track.as_ref(),
            rs.playback.status,
            current_pos,
        );
        broadcast_gossip(
            &state,
            &GossipMessage::Pause {
                requester_id,
                position_ms: current_pos,
            },
        )
        .await;
    }
    Ok(())
}

#[tauri::command]
pub async fn resume_playback(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let (requester_id, _, _) = local_peer_identity(&state).await;
    let current_pos = state.audio.lock().await.position_ms();
    let host_start_at_ms = host_scheduled_now_plus(&state, 250).await;

    let updated = {
        let mut room = state.room.lock().await;
        room.resume(current_pos, host_start_at_ms)
            .then(|| room.state().clone())
    };
    if let Some(rs) = updated {
        let _ = app.emit(EVENT_ROOM_STATE, &rs);
        state.media_keys.sync_state(
            rs.playback.current_track.as_ref(),
            rs.playback.status,
            current_pos,
        );
        broadcast_gossip(
            &state,
            &GossipMessage::Resume {
                requester_id,
                position_ms: current_pos,
                host_start_at_ms,
            },
        )
        .await;
        schedule_local_play(app, host_start_at_ms, None);
    }
    Ok(())
}

#[tauri::command]
pub async fn request_skip(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let (requester_id, track_id, outcome, updated_state) = {
        let mut room = state.room.lock().await;
        let local_id = room.state().local_peer_id.clone();
        let Some(track_id) = room.state().playback.current_track.as_ref().map(|t| t.id) else {
            return Ok(());
        };
        let outcome = room.request_skip(&local_id, track_id);
        (local_id, track_id, outcome, room.state().clone())
    };

    let _ = app.emit(EVENT_ROOM_STATE, &updated_state);
    broadcast_gossip(
        &state,
        &GossipMessage::VoteSkip {
            requester_id,
            track_id,
        },
    )
    .await;

    match outcome {
        SkipOutcome::OwnerSkip {
            skipped_track,
            next_track,
        } => {
            emit_system_chat(
                &app,
                ChatEntryKind::VoteSkip,
                format!("Morceau passé par son auteur : {}", skipped_track.title),
                None,
            );
            if let Some(next) = next_track {
                prepare_track_for_playback(app, next);
            } else {
                state.audio.lock().await.stop();
            }
        }
        SkipOutcome::VoteRecorded {
            votes, required, ..
        } => {
            emit_system_chat(
                &app,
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
                &app,
                ChatEntryKind::VoteSkip,
                format!(
                    "Vote adopté ({votes}/{required}) — {} passé.",
                    skipped_track.title
                ),
                None,
            );
            if let Some(next) = next_track {
                prepare_track_for_playback(app, next);
            } else {
                state.audio.lock().await.stop();
            }
        }
        SkipOutcome::AlreadyVoted { votes, required } => {
            emit_system_chat(
                &app,
                ChatEntryKind::System,
                format!("Vous avez déjà voté pour passer ({votes}/{required})."),
                None,
            );
        }
        SkipOutcome::NoActiveTrack | SkipOutcome::UnknownPeer | SkipOutcome::StaleTrack { .. } => {}
    }

    Ok(())
}

#[tauri::command]
pub async fn seek_track(
    position_ms: u64,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let (requester_id, _, _) = local_peer_identity(&state).await;
    let host_start_at_ms = host_scheduled_now_plus(&state, 200).await;

    let (was_playing, updated) = {
        let mut room = state.room.lock().await;
        if room.state().playback.current_track.is_some() {
            let is_playing = room.state().playback.status == PlaybackStatus::Playing;
            if is_playing {
                room.resume(position_ms, host_start_at_ms);
            } else {
                room.pause(position_ms);
            }
            (is_playing, Some(room.state().clone()))
        } else {
            (false, None)
        }
    };

    if let Some(rs) = updated {
        let _ = app.emit(EVENT_ROOM_STATE, &rs);
        if was_playing {
            broadcast_gossip(
                &state,
                &GossipMessage::Seek {
                    requester_id,
                    position_ms,
                    host_start_at_ms,
                },
            )
            .await;
            schedule_local_play(app, host_start_at_ms, Some(position_ms));
        } else {
            state.audio.lock().await.seek(position_ms);
            broadcast_gossip(
                &state,
                &GossipMessage::Pause {
                    requester_id,
                    position_ms,
                },
            )
            .await;
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn get_saved_channels(state: State<'_, AppState>) -> Result<Vec<SavedChannel>, String> {
    Ok(state.storage.load_channels())
}

#[tauri::command]
pub async fn delete_saved_channel(
    channel_id: String,
    state: State<'_, AppState>,
) -> Result<Vec<SavedChannel>, String> {
    state
        .storage
        .delete_channel(&channel_id)
        .map_err(|e| format!("{e:#}"))
}

#[tauri::command]
pub async fn get_favorites(state: State<'_, AppState>) -> Result<Vec<FavoriteTrack>, String> {
    Ok(state.storage.load_favorites())
}

#[tauri::command]
pub async fn toggle_favorite(
    track: FavoriteTrack,
    state: State<'_, AppState>,
) -> Result<(bool, Vec<FavoriteTrack>), String> {
    state
        .storage
        .toggle_favorite(track)
        .map_err(|e| format!("{e:#}"))
}

#[tauri::command]
pub async fn get_user_settings(state: State<'_, AppState>) -> Result<UserSettings, String> {
    Ok(state.storage.load_settings())
}

#[tauri::command]
pub async fn update_user_settings(
    settings: UserSettings,
    state: State<'_, AppState>,
) -> Result<UserSettings, String> {
    state
        .storage
        .save_settings(&settings)
        .map_err(|e| format!("{e:#}"))?;

    // Met à jour immédiatement le gain de normalisation audio si un morceau est actif
    let current_source = state
        .room
        .lock()
        .await
        .state()
        .playback
        .current_track
        .as_ref()
        .map(|t| t.source.clone());
    if let Some(src) = current_source {
        let gain = compute_normalization_gain(settings.audio_normalization, &src);
        state.audio.lock().await.set_normalization_gain(gain);
    }

    Ok(settings)
}

#[tauri::command]
pub async fn start_public_directory(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<PublicRoomAnnouncement>, String> {
    let settings = state.storage.load_settings();
    let secret_key = state
        .storage
        .load_or_create_secret_key()
        .map_err(|e| format!("{e:#}"))?;
    let mut dir = state.directory.lock().await;
    dir.start(app, secret_key, settings.privacy_relay_only)
        .await
        .map_err(|e| format!("{e:#}"))?;
    Ok(dir.active_rooms().await)
}

#[tauri::command]
pub async fn stop_public_directory(state: State<'_, AppState>) -> Result<(), String> {
    state.directory.lock().await.stop().await;
    Ok(())
}

#[tauri::command]
pub async fn list_public_rooms(
    state: State<'_, AppState>,
) -> Result<Vec<PublicRoomAnnouncement>, String> {
    Ok(state.directory.lock().await.active_rooms().await)
}
