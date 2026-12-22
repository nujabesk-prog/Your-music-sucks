//! Frontière Tauri — Commandes `#[tauri::command]` et émission d'événements backend -> frontend.
//!
//! STUB MINIMAL (Étape 1) : Sera enrichi progressivement aux Étapes 3, 4 et 5.

use serde::{Deserialize, Serialize};

use crate::audio::AudioManager;
use crate::p2p::{P2pManager, P2pStatus};
use crate::room::RoomManager;
use crate::ytdlp::MediaResolver;

/// État applicatif partagé injecté dans Tauri (`tauri::State`).
#[derive(Default)]
pub struct AppState {
    pub room: tokio::sync::Mutex<RoomManager>,
    pub p2p: tokio::sync::Mutex<P2pManager>,
    pub audio: tokio::sync::Mutex<AudioManager>,
    pub media: MediaResolver,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackendHealth {
    pub app_version: String,
    pub p2p_status: P2pStatus,
}

#[tauri::command]
pub async fn get_backend_health(
    state: tauri::State<'_, AppState>,
) -> Result<BackendHealth, String> {
    let p2p_status = state.p2p.lock().await.status();
    Ok(BackendHealth {
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        p2p_status,
    })
}
