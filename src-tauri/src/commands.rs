//! Frontière Tauri — Commandes `#[tauri::command]` et émission d'événements backend -> frontend.

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};
use uuid::Uuid;

use crate::audio::{AudioDeviceInfo, AudioManager};
use crate::p2p::{P2pManager, P2pStatus};
use crate::room::{PlaybackStatus, RoomManager, RoomState, SkipOutcome};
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

    // Identifiant local temporaire avant intégration Iroh EndpointId à l'Étape 5.
    let local_peer_id = format!("local-host-{}", Uuid::new_v4().simple());
    let manager = RoomManager::create_room(
        trimmed_room.to_string(),
        local_peer_id,
        trimmed_user.to_string(),
    );
    let snapshot_state = manager.state().clone();
    *state.room.lock().await = manager;

    // Ticket non encore généré tant que la couche Iroh (Étape 5) n'est pas active.
    *state.ticket.lock().await = None;
    let p2p_status = state.p2p.lock().await.status();

    let _ = app.emit(EVENT_ROOM_STATE, &snapshot_state);
    let _ = app.emit(EVENT_ROOM_TICKET, Option::<String>::None);
    let _ = app.emit(EVENT_P2P_STATUS, p2p_status);
    emit_system_chat(
        &app,
        ChatEntryKind::System,
        format!("Salon « {trimmed_room} » initialisé localement."),
        Some("Couche P2P Iroh & moteur audio natif à venir aux Étapes 4–5.".to_string()),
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
    *state.room.lock().await = RoomManager::new();
    *state.ticket.lock().await = None;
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

    let sender_name = {
        let room = state.room.lock().await;
        let rs = room.state();
        rs.peers
            .get(&rs.local_peer_id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "Vous".to_string())
    };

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
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Err("Indiquez une URL ou un titre à rechercher.".to_string());
    }
    let _ = state;
    emit_system_chat(
        &app,
        ChatEntryKind::System,
        format!("Demande reçue : {trimmed}"),
        Some("La résolution yt-dlp / Spotify sera branchée à l'Étape 4.".to_string()),
    );
    Ok(())
}

#[tauri::command]
pub async fn add_local_file(
    path: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("Chemin de fichier invalide.".to_string());
    }
    let _ = state;
    emit_system_chat(
        &app,
        ChatEntryKind::System,
        format!("Fichier reçu : {trimmed}"),
        Some("Le décodage Symphonia et le partage iroh-blobs seront branchés aux Étapes 4–5.".to_string()),
    );
    Ok(())
}

#[tauri::command]
pub async fn toggle_play_pause(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let updated = {
        let mut room = state.room.lock().await;
        let status = room.state().playback.status;
        let pos = room.state().playback.position_ms;
        let changed = match status {
            PlaybackStatus::Playing => room.pause(pos),
            PlaybackStatus::Paused | PlaybackStatus::Buffering => room.resume(pos, 0),
            PlaybackStatus::Idle => false,
        };
        if changed {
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

#[tauri::command]
pub async fn pause_playback(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let updated = {
        let mut room = state.room.lock().await;
        let pos = room.state().playback.position_ms;
        if room.pause(pos) {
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

#[tauri::command]
pub async fn resume_playback(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let updated = {
        let mut room = state.room.lock().await;
        let pos = room.state().playback.position_ms;
        if room.resume(pos, 0) {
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

#[tauri::command]
pub async fn request_skip(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let (outcome, updated_state) = {
        let mut room = state.room.lock().await;
        let local_id = room.state().local_peer_id.clone();
        let Some(track_id) = room.state().playback.current_track.as_ref().map(|t| t.id) else {
            return Ok(());
        };
        let outcome = room.request_skip(&local_id, track_id);
        (outcome, room.state().clone())
    };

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
