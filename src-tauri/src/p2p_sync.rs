//! Primitives pures de synchronisation P2P :
//! - Codec de tickets de salon (`RoomTicket`, zéro adresse IP directe)
//! - Annuaire décentralisé des salons publics (`PublicRoomAnnouncement`, TTL 30 s)
//! - Estimation d'offset sur horloge monotone (`Instant`, jamais `SystemTime`)
//! - Démarrage planifié adapté au RTT maximal
//! - Détection de dérive Heartbeat (> 100 ms)

use std::collections::{HashMap, VecDeque};
use std::str::FromStr;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use iroh::EndpointId;
use iroh_gossip::TopicId;
use serde::{Deserialize, Serialize};

use crate::room::{PlaybackState, PlaybackStatus};

const TICKET_PREFIX: &str = "vinyl1:";
/// Environ 10 minutes de mesures : pendant un gros transfert, les nouvelles sont toutes faussées
/// par l'attente dans le relais, et une mesure prise au calme reste la meilleure.
const MAX_CLOCK_SAMPLES: usize = 40;
/// Écart entre deux mesures, en plus de leur incertitude, qui trahit une horloge arrêtée (veille).
const CLOCK_JUMP_MS: u64 = 50;
pub const HEARTBEAT_DRIFT_THRESHOLD_MS: u64 = 100;
pub const PUBLIC_DIRECTORY_TTL_SECS: u64 = 30;
/// Nombre maximal de salons publics conservés simultanément dans l'annuaire local.
pub const MAX_PUBLIC_DIRECTORY_ENTRIES: usize = 200;
/// Longueur maximale autorisée pour `room_id` et `host_id` dans une annonce publique.
pub const MAX_DIRECTORY_ID_LEN: usize = 128;
/// Longueur maximale autorisée pour le nom d'un salon public.
pub const MAX_DIRECTORY_NAME_LEN: usize = 120;
/// Longueur maximale autorisée pour le titre du morceau en cours dans l'annuaire public.
pub const MAX_DIRECTORY_TRACK_TITLE_LEN: usize = 200;
/// Longueur maximale autorisée pour le ticket d'un salon public.
pub const MAX_DIRECTORY_TICKET_LEN: usize = 2048;

/// Topic `iroh-gossip` global déterministe pour l'annuaire des salons publics (zéro VPS).
pub fn public_directory_topic_id() -> TopicId {
    let hash = iroh_blobs::Hash::new(b"los-rodillos-player-public-directory-v1");
    TopicId::from_bytes(*hash.as_bytes())
}

/// Annonce légère diffusée toutes les 10 s par les salons publics sur le topic global.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicRoomAnnouncement {
    pub room_id: String,
    pub name: String,
    pub current_track_title: Option<String>,
    pub peer_count: usize,
    pub ticket: String,
    pub host_id: String,
}

impl PublicRoomAnnouncement {
    /// Valide les champs critiques (`room_id`, `host_id`, `ticket`, `name`) et tronque
    /// proprement les champs d'affichage anormalement longs (`name`, `current_track_title`).
    /// Retourne `false` si l'annonce doit être rejetée.
    pub fn sanitize(&mut self) -> bool {
        let room_id = self.room_id.trim();
        let host_id = self.host_id.trim();
        let ticket = self.ticket.trim();

        if room_id.is_empty()
            || room_id.len() > MAX_DIRECTORY_ID_LEN
            || room_id.chars().any(|c| c.is_control())
        {
            return false;
        }
        if host_id.is_empty()
            || host_id.len() > MAX_DIRECTORY_ID_LEN
            || host_id.chars().any(|c| c.is_control())
        {
            return false;
        }
        if ticket.is_empty()
            || ticket.len() > MAX_DIRECTORY_TICKET_LEN
            || ticket.chars().any(|c| c.is_control())
        {
            return false;
        }

        let sanitized_name = sanitize_display_text(&self.name, MAX_DIRECTORY_NAME_LEN);
        if sanitized_name.is_empty() {
            return false;
        }

        self.room_id = room_id.to_string();
        self.host_id = host_id.to_string();
        self.ticket = ticket.to_string();
        self.name = sanitized_name;
        self.current_track_title = self
            .current_track_title
            .as_deref()
            .map(|title| sanitize_display_text(title, MAX_DIRECTORY_TRACK_TITLE_LEN))
            .filter(|title| !title.is_empty());

        true
    }
}

fn sanitize_display_text(raw: &str, max_chars: usize) -> String {
    raw.trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(max_chars)
        .collect()
}

/// Cache mémoire des salons publics en direct avec expiration automatique après 30 secondes.
#[derive(Debug, Default)]
pub struct PublicDirectoryCache {
    entries: HashMap<String, (PublicRoomAnnouncement, Instant)>,
}

impl PublicDirectoryCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Insère ou met à jour une annonce dans le cache borné.
    ///
    /// Purge d'abord les salons expirés, met à jour un salon déjà présent même lorsque
    /// le cache est plein, et ignore les nouveaux salons au-delà de `MAX_PUBLIC_DIRECTORY_ENTRIES`.
    pub fn upsert(&mut self, mut announcement: PublicRoomAnnouncement, now: Instant) -> bool {
        self.prune_expired(now);
        if !announcement.sanitize() {
            return false;
        }
        if let Some(existing) = self.entries.get_mut(&announcement.room_id) {
            *existing = (announcement, now);
            return true;
        }
        if self.entries.len() >= MAX_PUBLIC_DIRECTORY_ENTRIES {
            return false;
        }
        self.entries
            .insert(announcement.room_id.clone(), (announcement, now));
        true
    }

    /// Supprime les salons n'ayant pas émis d'annonce depuis plus de 30 secondes.
    /// Retourne `true` si au moins un salon a expiré.
    pub fn prune_expired(&mut self, now: Instant) -> bool {
        let ttl = Duration::from_secs(PUBLIC_DIRECTORY_TTL_SECS);
        let before = self.entries.len();
        self.entries
            .retain(|_, (_, last_seen)| now.saturating_duration_since(*last_seen) <= ttl);
        self.entries.len() != before
    }

    /// Retourne la liste triée des salons publics actifs.
    pub fn active_rooms(&mut self, now: Instant) -> Vec<PublicRoomAnnouncement> {
        self.prune_expired(now);
        let mut list: Vec<PublicRoomAnnouncement> = self
            .entries
            .values()
            .map(|(ann, _)| ann.clone())
            .collect();
        list.sort_by(|a, b| {
            b.peer_count
                .cmp(&a.peer_count)
                .then_with(|| a.name.cmp(&b.name))
        });
        list
    }
}

/// Ticket de salon auto-portant permettant de rejoindre un salon P2P Iroh sans VPS.
///
/// Ne contient JAMAIS d'adresse IP directe (`SocketAddr`) afin de protéger la vie privée.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomTicket {
    pub topic: [u8; 32],
    pub host_id: String,
    pub room_name: String,
    #[serde(default)]
    pub is_public: bool,
    #[serde(default)]
    pub requires_password: bool,
    #[serde(default)]
    pub relay_url: Option<String>,
}

impl RoomTicket {
    pub fn new(topic: TopicId, host_id: EndpointId, room_name: String) -> Self {
        Self {
            topic: *topic.as_bytes(),
            host_id: host_id.to_string(),
            room_name,
            is_public: false,
            requires_password: false,
            relay_url: None,
        }
    }

    pub fn with_options(
        topic: TopicId,
        host_id: EndpointId,
        room_name: String,
        is_public: bool,
        requires_password: bool,
        relay_url: Option<String>,
    ) -> Self {
        Self {
            topic: *topic.as_bytes(),
            host_id: host_id.to_string(),
            room_name,
            is_public,
            requires_password,
            relay_url,
        }
    }

    pub fn topic_id(&self) -> TopicId {
        TopicId::from_bytes(self.topic)
    }

    pub fn host_endpoint_id(&self) -> Result<EndpointId> {
        EndpointId::from_str(&self.host_id).map_err(|e| {
            tracing::warn!("Identifiant d'hôte Iroh invalide dans le ticket: {e}");
            anyhow!("Impossible de joindre l'hôte du salon.")
        })
    }

    /// Encode le ticket en chaîne ASCII compacte (hex préfixé `vinyl1:`).
    pub fn encode(&self) -> Result<String> {
        let json = serde_json::to_vec(self).map_err(|e| {
            tracing::error!("Sérialisation ticket échouée: {e}");
            anyhow!("Impossible de générer le ticket du salon.")
        })?;
        let mut out = String::with_capacity(TICKET_PREFIX.len() + json.len() * 2);
        out.push_str(TICKET_PREFIX);
        for byte in json {
            use std::fmt::Write;
            let _ = write!(&mut out, "{byte:02x}");
        }
        Ok(out)
    }

    /// Décode un ticket `vinyl1:...`.
    pub fn decode(raw: &str) -> Result<Self> {
        let trimmed = raw.trim();
        let hex_part = trimmed
            .strip_prefix(TICKET_PREFIX)
            .ok_or_else(|| anyhow!("Ticket de salon invalide."))?;
        if hex_part.len() % 2 != 0 {
            return Err(anyhow!("Ticket de salon invalide."));
        }
        let mut bytes = Vec::with_capacity(hex_part.len() / 2);
        let raw_bytes = hex_part.as_bytes();
        for pair in raw_bytes.chunks_exact(2) {
            let s = std::str::from_utf8(pair).map_err(|_| anyhow!("Ticket de salon invalide."))?;
            let val = u8::from_str_radix(s, 16).map_err(|_| anyhow!("Ticket de salon invalide."))?;
            bytes.push(val);
        }
        let ticket: Self = serde_json::from_slice(&bytes).map_err(|e| {
            tracing::warn!("Contenu JSON du ticket invalide: {e}");
            anyhow!("Ticket de salon invalide.")
        })?;
        let _ = ticket.host_endpoint_id()?;
        Ok(ticket)
    }
}

/// Échantillon de mesure `Ping`/`Pong` sur horloge monotone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockSample {
    pub rtt_ms: u64,
    /// Décalage estimé : `host_ms ≈ local_ms + offset_ms`.
    pub offset_ms: i64,
}

/// Estimateur d'horloge monotone (`Instant`) — ne dépend jamais de `SystemTime`.
#[derive(Debug)]
pub struct MonotonicClockSync {
    epoch: Instant,
    samples: VecDeque<ClockSample>,
    next_seq: u64,
}

impl Default for MonotonicClockSync {
    fn default() -> Self {
        Self::new()
    }
}

impl MonotonicClockSync {
    pub fn new() -> Self {
        Self {
            epoch: Instant::now(),
            samples: VecDeque::with_capacity(MAX_CLOCK_SAMPLES),
            next_seq: 1,
        }
    }

    pub fn local_now_ms(&self) -> u64 {
        self.epoch.elapsed().as_millis() as u64
    }

    pub fn next_ping_seq(&mut self) -> u64 {
        let seq = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);
        seq
    }

    pub fn record_pong(
        &mut self,
        client_send_ms: u64,
        host_recv_ms: u64,
        host_send_ms: u64,
        client_recv_ms: u64,
    ) -> ClockSample {
        let total_elapsed = client_recv_ms.saturating_sub(client_send_ms);
        let host_processing = host_send_ms.saturating_sub(host_recv_ms);
        let rtt_ms = total_elapsed.saturating_sub(host_processing);

        let d1 = host_recv_ms as i64 - client_send_ms as i64;
        let d2 = host_send_ms as i64 - client_recv_ms as i64;
        let offset_ms = (d1 + d2) / 2;

        let sample = ClockSample { rtt_ms, offset_ms };
        // L'erreur d'une mesure ne dépasse jamais la moitié de son aller-retour.
        let jumped = self.best_sample().is_some_and(|best| {
            let uncertainty = (best.rtt_ms + rtt_ms) / 2 + CLOCK_JUMP_MS;
            best.offset_ms.abs_diff(offset_ms) > uncertainty
        });
        if jumped {
            self.samples.clear();
        }
        if self.samples.len() >= MAX_CLOCK_SAMPLES {
            self.samples.pop_front();
        }
        self.samples.push_back(sample);
        sample
    }

    pub fn best_sample(&self) -> Option<ClockSample> {
        self.samples.iter().copied().min_by_key(|s| s.rtt_ms)
    }

    pub fn has_samples(&self) -> bool {
        !self.samples.is_empty()
    }

    /// Oublie les mesures (changement d'hôte : l'ancienne horloge de référence n'existe plus).
    pub fn reset_samples(&mut self) {
        self.samples.clear();
    }

    pub fn estimated_offset_ms(&self) -> i64 {
        self.best_sample().map(|s| s.offset_ms).unwrap_or(0)
    }

    pub fn estimated_host_now_ms(&self) -> u64 {
        let local = self.local_now_ms() as i64;
        (local + self.estimated_offset_ms()).max(0) as u64
    }

    pub fn compute_scheduled_start_ms(&self, max_peer_rtt_ms: u64) -> u64 {
        let margin_ms = max_peer_rtt_ms.saturating_mul(2).clamp(250, 2_000);
        self.local_now_ms().saturating_add(margin_ms)
    }

    pub fn delay_until_host_time(&self, host_target_ms: u64) -> Duration {
        let est_host_now = self.estimated_host_now_ms();
        if host_target_ms > est_host_now {
            Duration::from_millis(host_target_ms - est_host_now)
        } else {
            Duration::ZERO
        }
    }
}

/// Position que l'hôte aura atteinte à `host_time_ms`, connaissant le point de départ planifié.
pub fn position_at_host_time(position_ms: u64, host_start_at_ms: u64, host_time_ms: u64) -> u64 {
    position_ms.saturating_add(host_time_ms.saturating_sub(host_start_at_ms))
}

/// Position à afficher maintenant. L'état du salon ne garde que le dernier point de départ connu.
/// `host_now_ms` vaut `None` tant que l'horloge de l'hôte n'a pas été mesurée.
pub fn displayed_position_ms(playback: &PlaybackState, host_now_ms: Option<u64>) -> u64 {
    match (playback.status, playback.host_start_at_ms, host_now_ms) {
        (PlaybackStatus::Playing, Some(start_at), Some(now)) => {
            position_at_host_time(playback.position_ms, start_at, now)
        }
        _ => playback.position_ms,
    }
}

/// Vérifie la dérive lors d'un Heartbeat Sync : retourne `Some(expected_pos_ms)`
/// uniquement si l'écart dépasse strictement 100 ms.
pub fn compute_heartbeat_correction(local_pos_ms: u64, expected_pos_ms: u64) -> Option<u64> {
    let drift = local_pos_ms.abs_diff(expected_pos_ms);
    if drift > HEARTBEAT_DRIFT_THRESHOLD_MS {
        Some(expected_pos_ms)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_ticket_encode_decode_roundtrip() {
        let secret = iroh::SecretKey::from_bytes(&[0x11; 32]);
        let host_id = secret.public();
        let topic = TopicId::from_bytes([0x42; 32]);
        let ticket = RoomTicket::with_options(
            topic,
            host_id,
            "Salon Rodillos".to_string(),
            true,
            false,
            Some("https://euc1-1.relay.n0.iroh-canary.iroh.link/".to_string()),
        );

        let encoded = ticket.encode().expect("encode ticket");
        assert!(encoded.starts_with(TICKET_PREFIX));

        let decoded = RoomTicket::decode(&encoded).expect("decode ticket");
        assert_eq!(decoded, ticket);
        assert_eq!(decoded.host_endpoint_id().expect("host id"), host_id);
        assert_eq!(decoded.topic_id(), topic);

        assert!(RoomTicket::decode("invalid-ticket").is_err());
    }

    #[test]
    fn public_directory_cache_expires_inactive_rooms_after_30s() {
        let mut cache = PublicDirectoryCache::new();
        let t0 = Instant::now();

        let room_a = PublicRoomAnnouncement {
            room_id: "r-a".to_string(),
            name: "Club A".to_string(),
            current_track_title: Some("Track 1".to_string()),
            peer_count: 3,
            ticket: "vinyl1:aa".to_string(),
            host_id: "host-a".to_string(),
        };
        let room_b = PublicRoomAnnouncement {
            room_id: "r-b".to_string(),
            name: "Club B".to_string(),
            current_track_title: None,
            peer_count: 5,
            ticket: "vinyl1:bb".to_string(),
            host_id: "host-b".to_string(),
        };

        cache.upsert(room_a.clone(), t0);
        cache.upsert(room_b, t0 + Duration::from_secs(20));

        // À t0 + 25s, les deux sont actifs et triés par peer_count décroissant
        let active_25 = cache.active_rooms(t0 + Duration::from_secs(25));
        assert_eq!(active_25.len(), 2);
        assert_eq!(active_25[0].room_id, "r-b");

        // À t0 + 35s, room_a (> 30s) expire, room_b (15s) reste actif
        let active_35 = cache.active_rooms(t0 + Duration::from_secs(35));
        assert_eq!(active_35.len(), 1);
        assert_eq!(active_35[0].room_id, "r-b");
    }

    #[test]
    fn public_directory_cache_enforces_entry_cap_allows_updates_and_frees_after_expiry() {
        let mut cache = PublicDirectoryCache::new();
        let t0 = Instant::now();

        for idx in 0..MAX_PUBLIC_DIRECTORY_ENTRIES {
            let accepted = cache.upsert(
                PublicRoomAnnouncement {
                    room_id: format!("room-{idx}"),
                    name: format!("Salon {idx}"),
                    current_track_title: None,
                    peer_count: 1,
                    ticket: format!("vinyl1:{idx:04x}"),
                    host_id: format!("host-{idx}"),
                },
                t0,
            );
            assert!(accepted, "entry {idx} should be accepted");
        }
        assert_eq!(cache.active_rooms(t0).len(), MAX_PUBLIC_DIRECTORY_ENTRIES);

        // Un nouveau salon au-delà du plafond est ignoré
        let rejected = cache.upsert(
            PublicRoomAnnouncement {
                room_id: "room-overflow".to_string(),
                name: "Salon Trop Plein".to_string(),
                current_track_title: None,
                peer_count: 10,
                ticket: "vinyl1:ffff".to_string(),
                host_id: "host-overflow".to_string(),
            },
            t0 + Duration::from_secs(5),
        );
        assert!(!rejected);
        assert_eq!(
            cache.active_rooms(t0 + Duration::from_secs(5)).len(),
            MAX_PUBLIC_DIRECTORY_ENTRIES
        );

        // La mise à jour d'un salon déjà enregistré reste autorisée même quand le cache est plein
        let updated = cache.upsert(
            PublicRoomAnnouncement {
                room_id: "room-0".to_string(),
                name: "Salon 0 Mis à Jour".to_string(),
                current_track_title: Some("Nouveau Morceau".to_string()),
                peer_count: 42,
                ticket: "vinyl1:0000".to_string(),
                host_id: "host-0".to_string(),
            },
            t0 + Duration::from_secs(15),
        );
        assert!(updated);
        let active_15 = cache.active_rooms(t0 + Duration::from_secs(15));
        assert_eq!(active_15.len(), MAX_PUBLIC_DIRECTORY_ENTRIES);
        assert_eq!(active_15[0].room_id, "room-0");
        assert_eq!(active_15[0].peer_count, 42);

        // Après expiration des 199 autres salons (t0 + 35s), seul room-0 (20s) reste actif
        // et un nouveau salon peut à nouveau être inséré
        let accepted_after_expiry = cache.upsert(
            PublicRoomAnnouncement {
                room_id: "room-new".to_string(),
                name: "Salon Libre".to_string(),
                current_track_title: None,
                peer_count: 2,
                ticket: "vinyl1:aaaa".to_string(),
                host_id: "host-new".to_string(),
            },
            t0 + Duration::from_secs(35),
        );
        assert!(accepted_after_expiry);
        let active_35 = cache.active_rooms(t0 + Duration::from_secs(35));
        assert_eq!(active_35.len(), 2);
        assert!(active_35.iter().any(|r| r.room_id == "room-0"));
        assert!(active_35.iter().any(|r| r.room_id == "room-new"));
    }

    #[test]
    fn public_directory_cache_truncates_long_display_fields_and_rejects_oversized_ids() {
        let mut cache = PublicDirectoryCache::new();
        let t0 = Instant::now();

        let accepted = cache.upsert(
            PublicRoomAnnouncement {
                room_id: "r-long".to_string(),
                name: "A".repeat(MAX_DIRECTORY_NAME_LEN + 50),
                current_track_title: Some("T".repeat(MAX_DIRECTORY_TRACK_TITLE_LEN + 50)),
                peer_count: 1,
                ticket: "vinyl1:aa".to_string(),
                host_id: "host-a".to_string(),
            },
            t0,
        );
        assert!(accepted);
        let rooms = cache.active_rooms(t0);
        assert_eq!(rooms.len(), 1);
        assert_eq!(rooms[0].name.chars().count(), MAX_DIRECTORY_NAME_LEN);
        assert_eq!(
            rooms[0]
                .current_track_title
                .as_ref()
                .map(|s| s.chars().count()),
            Some(MAX_DIRECTORY_TRACK_TITLE_LEN)
        );

        let rejected = cache.upsert(
            PublicRoomAnnouncement {
                room_id: "x".repeat(MAX_DIRECTORY_ID_LEN + 1),
                name: "Valid".to_string(),
                current_track_title: None,
                peer_count: 1,
                ticket: "vinyl1:bb".to_string(),
                host_id: "host-b".to_string(),
            },
            t0,
        );
        assert!(!rejected);
    }

    #[test]
    fn public_directory_topic_id_is_deterministic() {
        assert_eq!(public_directory_topic_id(), public_directory_topic_id());
    }

    #[test]
    fn monotonic_clock_selects_min_rtt_sample_ignoring_jitter() {
        let mut clock = MonotonicClockSync::new();
        clock.record_pong(1000, 6200, 6202, 1222);
        clock.record_pong(2000, 7010, 7010, 2020);
        clock.record_pong(3000, 8110, 8114, 3144);

        let best = clock.best_sample().expect("best sample");
        assert_eq!(best.rtt_ms, 20);
        assert_eq!(best.offset_ms, 5000);
        assert_eq!(clock.estimated_offset_ms(), 5000);
    }

    #[test]
    fn a_calm_measure_survives_a_long_transfer_but_not_a_clock_jump() {
        let mut clock = MonotonicClockSync::new();
        clock.record_pong(1_000, 6_010, 6_010, 1_020);
        // Transfert en cours : 2 secondes d'attente dans un seul sens.
        for i in 1..=20 {
            let sent = 1_000 + i * 15_000;
            clock.record_pong(sent, sent + 5_010, sent + 5_010, sent + 2_020);
        }
        assert_eq!(clock.estimated_offset_ms(), 5_000);

        // Un des deux ordinateurs s'est mis en veille : seules les nouvelles mesures comptent.
        clock.record_pong(400_000, 465_010, 465_010, 400_020);
        assert_eq!(clock.estimated_offset_ms(), 65_000);
    }

    #[test]
    fn heartbeat_correction_triggers_only_above_100ms() {
        assert_eq!(compute_heartbeat_correction(10_000, 10_050), None);
        assert_eq!(compute_heartbeat_correction(10_000, 10_100), None);
        assert_eq!(compute_heartbeat_correction(10_000, 10_101), Some(10_101));
        assert_eq!(compute_heartbeat_correction(10_250, 10_000), Some(10_000));
    }

    #[test]
    fn scheduled_start_margin_clamps_between_250ms_and_2000ms() {
        let clock = MonotonicClockSync::new();
        let now = clock.local_now_ms();
        let fast = clock.compute_scheduled_start_ms(10);
        assert!(fast >= now + 250);
        let slow = clock.compute_scheduled_start_ms(5000);
        assert!(slow <= now + 2_050);
    }

    #[test]
    fn position_at_host_time_follows_the_host_clock() {
        // Départ planifié à t=1000 depuis la position 5000.
        assert_eq!(position_at_host_time(5_000, 1_000, 900), 5_000);
        assert_eq!(position_at_host_time(5_000, 1_000, 1_000), 5_000);
        assert_eq!(position_at_host_time(5_000, 1_000, 4_500), 8_500);
    }

    #[test]
    fn displayed_position_moves_only_while_playing_with_a_known_clock() {
        let mut playback = PlaybackState {
            status: PlaybackStatus::Playing,
            position_ms: 5_000,
            host_start_at_ms: Some(1_000),
            ..PlaybackState::default()
        };
        assert_eq!(displayed_position_ms(&playback, Some(23_000)), 27_000);
        // Départ planifié mais pas encore atteint, puis horloge inconnue.
        assert_eq!(displayed_position_ms(&playback, Some(800)), 5_000);
        assert_eq!(displayed_position_ms(&playback, None), 5_000);

        playback.status = PlaybackStatus::Paused;
        playback.host_start_at_ms = None;
        assert_eq!(displayed_position_ms(&playback, Some(23_000)), 5_000);
    }
}
