//! Media Resolver — Wrapper asynchrone `yt-dlp` et résolution oEmbed Spotify.
//!
//! STUB MINIMAL (Étape 1) : Sera implémenté intégralement à l'Étape 4.

use serde::{Deserialize, Serialize};

/// Statut de disponibilité de `yt-dlp` dans le `PATH`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct YtDlpStatus {
    pub available: bool,
    pub version: Option<String>,
}

/// Gestionnaire de résolution média (stub Étape 1).
#[derive(Debug, Default)]
pub struct MediaResolver;

impl MediaResolver {
    pub fn new() -> Self {
        Self
    }

    /// Stub Étape 1 : la vérification réelle du binaire `yt-dlp` sera implémentée à l'Étape 4.
    pub async fn check_availability(&self) -> YtDlpStatus {
        YtDlpStatus::default()
    }
}
