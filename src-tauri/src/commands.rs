//! Frontière Tauri — Commandes `#[tauri::command]` et émission d'événements backend -> frontend.

use std::collections::HashMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};
use uuid::Uuid;

use crate::audio::{probe_audio_metadata, AudioDeviceInfo, AudioManager};
use crate::p2p::{P2pManager, P2pStatus};
use crate::room::{PlaybackStatus, RoomManager, RoomState, SkipOutcome, Track, TrackSource};
use crate::ytdlp::{MediaResolver, YtDlpStatus};

pub const EVENT_ROOM_STATE: &str = "room:state-updated";
pub const EVENT_ROOM_TICKET: &str = "room:ticket-updated";
pub const EVENT_P2P_STATUS: &str = "p2p:status-updated";
pub const EVENT_CHAT_MESSAGE: &str = "chat:message";

/// État applicatif partagé injecté dans Tauri (`tauri::State`).
#[derive(Default)]
pub struct AppState {
    pub room: tokio::sync::Mutex<RoomManager>,
    pub p2p: tokio::sync::Mutex<P2pManager>,
    pub audio: tokio::sync::Mutex<AudioManager>,
    pub media: MediaResolver,
    pub ticket: tokio::sync::Mutex<Option<String>>,
    /// Associe chaque `TrackId` à son chemin local sur disque (local, cache yt-dlp ou blob Iroh).
    pub track_files: tokio::sync::Mutex<HashMap<Uuid, PathBuf>>,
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

fn emit_system_chat(app: &AppHandle, kind: ChatEntryKind, content: String, meta: Option<String>) {
    let entry = ChatEntry {
        id: Uuid::new_v4(),
        kind,
        sender_name: "Système".to_string(),
        content,
        meta,
    };
    let _ = app.emit(EVENT_CHAT_MESSAGE, entry);
}

async fn local_peer_identity(state: &AppState) -> (String, String) {
    let room = state.room.lock().await;
    let rs = room.state();
    let id = rs.local_peer_id.clone();
    let name = rs
        .peers
        .get(&id)
        .map(|p| p.name.clone())
        .unwrap_or_else(|| "Vous".to_string());
    (id, name)
}

async fn enqueue_and_maybe_play(
    track: Track,
    file_path: PathBuf,
    app: &AppHandle,
    state: &AppState,
) {
    let track_id = track.id;
    let badge = track.quality.badge_label(&track.source);
    let summary = format!("{} — {}", track.title, track.artist);
    let added_by = track.added_by_name.clone();

    state.track_files.lock().await.insert(track_id, file_path.clone());

    let (became_active, snapshot) = {
        let mut room = state.room.lock().await;
        let active = room.enqueue_track(track);
        if active {
            room.start_playback(track_id, 0, 0);
        }
        (active, room.state().clone())
    };

    if became_active {
        let audio = state.audio.lock().await;
        audio.load_file(file_path, true, 0);
    }

    let _ = app.emit(EVENT_ROOM_STATE, snapshot);
    emit_system_chat(
        app,
        ChatEntryKind::TrackAdded,
        format!("Ajouté : {summary}"),
        Some(format!("{badge} · par {added_by}")),
    );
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
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<RoomSessionSnapshot, String> {
    let trimmed_room = room_name.trim();
    let trimmed_user = username.trim();
    if trimmed_room.is_empty() || trimmed_user.is_empty() {
        return Err("Le nom du salon et le pseudo sont requis.".to_string());
    }

    let local_peer_id = format!("local-host-{}", Uuid::new_v4().simple());
    let manager = RoomManager::create_room(
        trimmed_room.to_string(),
        local_peer_id,
        trimmed_user.to_string(),
    );
    let snapshot_state = manager.state().clone();
    *state.room.lock().await = manager;
    *state.ticket.lock().await = None;
    state.track_files.lock().await.clear();
    state.audio.lock().await.stop();

    let p2p_status = state.p2p.lock().await.status();

    let _ = app.emit(EVENT_ROOM_STATE, &snapshot_state);
    let _ = app.emit(EVENT_ROOM_TICKET, Option::<String>::None);
    let _ = app.emit(EVENT_P2P_STATUS, p2p_status);
    emit_system_chat(
        &app,
        ChatEntryKind::System,
        format!("Salon « {trimmed_room} » prêt (moteur audio natif actif)."),
        Some("Couche P2P Iroh multi-pairs à venir à l'Étape 5.".to_string()),
    );

    Ok(RoomSessionSnapshot {
        state: snapshot_state,
        ticket: None,
        p2p_status,
    })
}

#[tauri::command]
pub async fn join_room(
    ticket: String,
    username: String,
    state: State<'_, AppState>,
) -> Result<RoomSessionSnapshot, String> {
    if ticket.trim().is_empty() || username.trim().is_empty() {
        return Err("Le ticket de salon et le pseudo sont requis.".to_string());
    }
    let _ = state;
    Err("La connexion P2P par ticket Iroh sera activée à l'Étape 5.".to_string())
}

#[tauri::command]
pub async fn leave_room(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    state.audio.lock().await.stop();
    *state.room.lock().await = RoomManager::new();
    *state.ticket.lock().await = None;
    state.track_files.lock().await.clear();
    let p2p_status = state.p2p.lock().await.status();

    let _ = app.emit(EVENT_ROOM_STATE, RoomState::default());
    let _ = app.emit(EVENT_ROOM_TICKET, Option::<String>::None);
    let _ = app.emit(EVENT_P2P_STATUS, p2p_status);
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

    let (_, sender_name) = local_peer_identity(&state).await;
    let is_command = trimmed.starts_with('!') || trimmed.starts_with("m!");
    let entry = ChatEntry {
        id: Uuid::new_v4(),
        kind: if is_command {
            ChatEntryKind::Command
        } else {
            ChatEntryKind::User
        },
        sender_name,
        content: trimmed.to_string(),
        meta: None,
    };
    let _ = app.emit(EVENT_CHAT_MESSAGE, entry);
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

    emit_system_chat(
        &app,
        ChatEntryKind::System,
        format!("Résolution média : {trimmed}…"),
        None,
    );

    let resolved = state
        .media
        .resolve_and_download(&trimmed)
        .await
        .map_err(|e| format!("{e:#}"))?;

    let (added_by, added_by_name) = local_peer_identity(&state).await;
    let track = Track {
        id: Uuid::new_v4(),
        title: resolved.title,
        artist: resolved.artist,
        duration_ms: resolved.duration_ms,
        source: resolved.source,
        quality: resolved.quality,
        cover_url: resolved.cover_url,
        blob_hash: None,
        file_ext: resolved.file_ext,
        added_by,
        added_by_name,
    };

    enqueue_and_maybe_play(track, resolved.file_path, &app, &state).await;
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

    let (added_by, added_by_name) = local_peer_identity(&state).await;
    let track = Track {
        id: Uuid::new_v4(),
        title: probed.title,
        artist: probed.artist,
        duration_ms: probed.duration_ms,
        source: TrackSource::LocalFile,
        quality: probed.quality,
        cover_url: None,
        blob_hash: None,
        file_ext: probed.file_ext,
        added_by,
        added_by_name,
    };

    enqueue_and_maybe_play(track, file_path, &app, &state).await;
    Ok(())
}

#[tauri::command]
pub async fn toggle_play_pause(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let current_pos = state.audio.lock().await.position_ms();
    let (new_playing, updated) = {
        let mut room = state.room.lock().await;
        let status = room.state().playback.status;
        match status {
            PlaybackStatus::Playing => {
                let changed = room.pause(current_pos);
                (Some(false), changed.then(|| room.state().clone()))
            }
            PlaybackStatus::Paused | PlaybackStatus::Buffering => {
                let changed = room.resume(current_pos, 0);
                (Some(true), changed.then(|| room.state().clone()))
            }
            PlaybackStatus::Idle => (None, None),
        }
    };

    if let Some(play) = new_playing {
        let audio = state.audio.lock().await;
        if play {
            audio.play();
        } else {
            audio.pause();
        }
    }
    if let Some(rs) = updated {
        let _ = app.emit(EVENT_ROOM_STATE, rs);
    }
    Ok(())
}

#[tauri::command]
pub async fn pause_playback(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let current_pos = state.audio.lock().await.position_ms();
    state.audio.lock().await.pause();
    let updated = {
        let mut room = state.room.lock().await;
        room.pause(current_pos).then(|| room.state().clone())
    };
    if let Some(rs) = updated {
        let _ = app.emit(EVENT_ROOM_STATE, rs);
    }
    Ok(())
}

#[tauri::command]
pub async fn resume_playback(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let current_pos = state.audio.lock().await.position_ms();
    state.audio.lock().await.play();
    let updated = {
        let mut room = state.room.lock().await;
        room.resume(current_pos, 0).then(|| room.state().clone())
    };
    if let Some(rs) = updated {
        let _ = app.emit(EVENT_ROOM_STATE, rs);
    }
    Ok(())
}

#[tauri::command]
pub async fn request_skip(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let (outcome, next_track_id, updated_state) = {
        let mut room = state.room.lock().await;
        let local_id = room.state().local_peer_id.clone();
        let Some(track_id) = room.state().playback.current_track.as_ref().map(|t| t.id) else {
            return Ok(());
        };
        let outcome = room.request_skip(&local_id, track_id);
        let next_id = match &outcome {
            SkipOutcome::OwnerSkip { next_track, .. }
            | SkipOutcome::VotePassed { next_track, .. } => next_track.as_ref().map(|t| t.id),
            _ => None,
        };
        if let Some(id) = next_id {
            room.start_playback(id, 0, 0);
        }
        (outcome, next_id, room.state().clone())
    };

    match &outcome {
        SkipOutcome::OwnerSkip { .. } | SkipOutcome::VotePassed { .. } => {
            if let Some(next_id) = next_track_id {
                let maybe_path = state.track_files.lock().await.get(&next_id).cloned();
                let audio = state.audio.lock().await;
                if let Some(path) = maybe_path {
                    audio.load_file(path, true, 0);
                } else {
                    audio.stop();
                }
            } else {
                state.audio.lock().await.stop();
            }
        }
        _ => {}
    }

    let _ = app.emit(EVENT_ROOM_STATE, updated_state);

    match outcome {
        SkipOutcome::OwnerSkip { skipped_track, .. } => {
            emit_system_chat(
                &app,
                ChatEntryKind::VoteSkip,
                format!("Morceau passé par son auteur : {}", skipped_track.title),
                None,
            );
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
            ..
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
    state.audio.lock().await.seek(position_ms);
    let updated = {
        let mut room = state.room.lock().await;
        if room.state().playback.current_track.is_some() {
            let is_playing = room.state().playback.status == PlaybackStatus::Playing;
            if is_playing {
                room.resume(position_ms, 0);
            } else {
                room.pause(position_ms);
            }
            Some(room.state().clone())
        } else {
            None
        }
    };
    if let Some(rs) = updated {
        let _ = app.emit(EVENT_ROOM_STATE, rs);
    }
    Ok(())
}
