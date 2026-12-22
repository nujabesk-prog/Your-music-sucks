//! P2P Manager — Couche réseau Iroh (`iroh`, `iroh-gossip`, `iroh-blobs`),
//! tickets de salon, distribution bit-exact et synchronisation horloge monotone.
//!
//! STUB MINIMAL (Étape 1) : Sera implémenté intégralement à l'Étape 5.

use serde::{Deserialize, Serialize};

/// Statut de la connexion P2P (stub Étape 1).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum P2pStatus {
    #[default]
    Disconnected,
    Connecting,
    ConnectedDirect,
    ConnectedRelay,
}

/// Gestionnaire P2P Iroh (stub Étape 1).
#[derive(Debug, Default)]
pub struct P2pManager {
    status: P2pStatus,
}

impl P2pManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn status(&self) -> P2pStatus {
        self.status
    }
}
