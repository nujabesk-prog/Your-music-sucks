//! Room Manager — État autoritaire du salon, file d'attente, votes et quorum.
//!
//! STUB MINIMAL (Étape 1) : Sera implémenté intégralement à l'Étape 2.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Identifiant de pair logique (sera adossé à l'EndpointId Iroh à l'Étape 5).
pub type PeerId = String;

/// Identifiant unique d'un morceau dans la file d'attente.
pub type TrackId = Uuid;

/// État autoritaire minimal du salon (stub Étape 1).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RoomState {
    pub room_name: String,
    pub is_host: bool,
}

/// Gestionnaire du salon (stub Étape 1).
#[derive(Debug, Default)]
pub struct RoomManager {
    state: RoomState,
}

impl RoomManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn state(&self) -> &RoomState {
        &self.state
    }
}
