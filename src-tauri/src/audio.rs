//! Audio Manager — Moteur audio natif (`symphonia`, `rubato`, `ringbuf`, `cpal`).
//!
//! STUB MINIMAL (Étape 1) : Sera implémenté intégralement à l'Étape 4.

use serde::{Deserialize, Serialize};

/// Description d'un périphérique de sortie audio (`cpal`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

/// Gestionnaire audio natif (stub Étape 1).
#[derive(Debug, Default)]
pub struct AudioManager {
    volume: f32,
}

impl AudioManager {
    pub fn new() -> Self {
        Self { volume: 1.0 }
    }

    pub fn volume(&self) -> f32 {
        self.volume
    }
}
