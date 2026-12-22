//! Contrôles multimédia système (`souvlaki`) :
//! MPRIS (Linux/Hyprland/Waybar), SMTC (Windows) et Now Playing (macOS).

use std::sync::Mutex;
use std::time::Duration;

use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig};
use tauri::{AppHandle, Emitter};

use crate::p2p_guards::sanitize_cover_url;
use crate::room::{PlaybackStatus, Track};

pub const EVENT_OS_MEDIA_ACTION: &str = "media:os-action";

/// Gestionnaire thread-safe des contrôles multimédia OS (`souvlaki`).
pub struct MediaKeysManager {
    controls: Mutex<Option<MediaControls>>,
}

impl Default for MediaKeysManager {
    fn default() -> Self {
        Self {
            controls: Mutex::new(None),
        }
    }
}

impl MediaKeysManager {
    /// Initialise `souvlaki::MediaControls` et branche les touches Play/Pause/Toggle/Next.
    /// Ne panique jamais si D-Bus / SMTC / MPRIS est indisponible.
    pub fn init(app: &AppHandle) -> Self {
        #[cfg(not(target_os = "windows"))]
        let hwnd = None;

        #[cfg(target_os = "windows")]
        let hwnd = {
            use tauri::Manager;
            app.get_webview_window("main")
                .and_then(|win| win.hwnd().ok())
                .map(|h| h.0 as *mut std::ffi::c_void)
        };

        let config = PlatformConfig {
            dbus_name: "los_rodillos_player",
            display_name: "LOS RODILLOS PLAYER",
            hwnd,
        };

        let mut controls = match MediaControls::new(config) {
            Ok(c) => c,
            Err(err) => {
                tracing::warn!("Contrôles multimédia OS indisponibles (souvlaki): {err:?}");
                return Self::default();
            }
        };

        let app_handle = app.clone();
        if let Err(err) = controls.attach(move |event: MediaControlEvent| {
            let action = match event {
                MediaControlEvent::Play => Some("play"),
                MediaControlEvent::Pause => Some("pause"),
                MediaControlEvent::Toggle => Some("toggle"),
                MediaControlEvent::Next => Some("next"),
                _ => None,
            };
            if let Some(act) = action {
                let _ = app_handle.emit(EVENT_OS_MEDIA_ACTION, act);
            }
        }) {
            tracing::warn!("Échec attachement événements souvlaki: {err:?}");
            return Self::default();
        }

        Self {
            controls: Mutex::new(Some(controls)),
        }
    }

    /// Synchronise les métadonnées (titre, artiste, pochette, durée) et l'état de lecture avec l'OS.
    pub fn sync_state(&self, track: Option<&Track>, status: PlaybackStatus, position_ms: u64) {
        let Ok(mut guard) = self.controls.lock() else {
            return;
        };
        let Some(ref mut controls) = *guard else {
            return;
        };

        if let Some(t) = track {
            let safe_cover = t.cover_url.as_deref().and_then(sanitize_cover_url);
            let metadata = MediaMetadata {
                title: Some(&t.title),
                artist: Some(&t.artist),
                album: Some("LOS RODILLOS PLAYER"),
                cover_url: safe_cover.as_deref(),
                duration: (t.duration_ms > 0).then(|| Duration::from_millis(t.duration_ms)),
            };
            let _ = controls.set_metadata(metadata);
        }

        let pos = Some(MediaPosition(Duration::from_millis(position_ms)));
        let playback = match status {
            PlaybackStatus::Playing => MediaPlayback::Playing { progress: pos },
            PlaybackStatus::Paused | PlaybackStatus::Buffering => {
                MediaPlayback::Paused { progress: pos }
            }
            PlaybackStatus::Idle => MediaPlayback::Stopped,
        };
        let _ = controls.set_playback(playback);
    }
}
