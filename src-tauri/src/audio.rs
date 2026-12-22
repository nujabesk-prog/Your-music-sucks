//! Audio Manager — Moteur audio natif (`symphonia`, `rubato`, `ringbuf`, `cpal`).
//!
//! STUB MINIMAL (Étapes 1–3) : Sera implémenté intégralement à l'Étape 4.

use serde::{Deserialize, Serialize};

/// Description d'un périphérique de sortie audio (`cpal`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

/// Gestionnaire audio natif (stub Étapes 1–3).
#[derive(Debug)]
pub struct AudioManager {
    volume: f32,
    selected_device_id: Option<String>,
}

impl Default for AudioManager {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioManager {
    pub fn new() -> Self {
        Self {
            volume: 0.85,
            selected_device_id: None,
        }
    }

    pub fn volume(&self) -> f32 {
        self.volume
    }

    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, 1.0);
    }

    pub fn selected_device_id(&self) -> Option<&str> {
        self.selected_device_id.as_deref()
    }

    pub fn select_device(&mut self, device_id: String) {
        self.selected_device_id = Some(device_id);
    }

    /// Stub : l'énumération réelle des périphériques `cpal` sera implémentée à l'Étape 4.
    pub fn list_devices(&self) -> Vec<AudioDeviceInfo> {
        vec![AudioDeviceInfo {
            id: "default".to_string(),
            name: "Sortie système par défaut (stub Étape 4)".to_string(),
            is_default: true,
        }]
    }
}
