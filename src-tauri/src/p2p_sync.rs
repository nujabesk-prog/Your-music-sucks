//! Primitives pures de synchronisation P2P :
//! - Codec de tickets de salon (`RoomTicket`, zéro adresse IP directe)
//! - Annuaire décentralisé des salons publics (`PublicRoomAnnouncement`, TTL 30 s)
//! - Estimation d'offset sur horloge monotone (`Instant`, jamais `SystemTime`)
//! - Démarrage planifié adapté au RTT maximal
//! - Détection de dérive Heartbeat (> 100 ms)

use std::collections::{HashMap, VecDeque};
use std::str::FromStr;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context, Result};
use iroh::EndpointId;
use iroh_gossip::TopicId;
use serde::{Deserialize, Serialize};

const TICKET_PREFIX: &str = "vinyl1:";
const MAX_CLOCK_SAMPLES: usize = 5;
pub const HEARTBEAT_DRIFT_THRESHOLD_MS: u64 = 100;
pub const PUBLIC_DIRECTORY_TTL_SECS: u64 = 30;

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

/// Cache mémoire des salons publics en direct avec expiration automatique après 30 secondes.
#[derive(Debug, Default)]
pub struct PublicDirectoryCache {
    entries: HashMap<String, (PublicRoomAnnouncement, Instant)>,
}

impl PublicDirectoryCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn upsert(&mut self, announcement: PublicRoomAnnouncement, now: Instant) {
        self.entries
            .insert(announcement.room_id.clone(), (announcement, now));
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
        EndpointId::from_str(&self.host_id)
            .map_err(|e| anyhow!("Identifiant d'hôte Iroh invalide dans le ticket: {e}"))
    }

    /// Encode le ticket en chaîne ASCII compacte (hex préfixé `vinyl1:`).
    pub fn encode(&self) -> Result<String> {
        let json = serde_json::to_vec(self).context("Sérialisation ticket échouée")?;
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
            .ok_or_else(|| anyhow!("Format de ticket invalide (préfixe '{TICKET_PREFIX}' attendu)"))?;
        if hex_part.len() % 2 != 0 {
            return Err(anyhow!("Longueur de ticket invalide"));
        }
        let mut bytes = Vec::with_capacity(hex_part.len() / 2);
        let raw_bytes = hex_part.as_bytes();
        for pair in raw_bytes.chunks_exact(2) {
            let s = std::str::from_utf8(pair).map_err(|_| anyhow!("Ticket non-UTF8"))?;
            let val = u8::from_str_radix(s, 16).map_err(|_| anyhow!("Caractère hex invalide"))?;
            bytes.push(val);
        }
        let ticket: Self =
            serde_json::from_slice(&bytes).context("Contenu JSON du ticket invalide")?;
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
        if self.samples.len() >= MAX_CLOCK_SAMPLES {
            self.samples.pop_front();
        }
        self.samples.push_back(sample);
        sample
    }

    pub fn best_sample(&self) -> Option<ClockSample> {
        self.samples.iter().copied().min_by_key(|s| s.rtt_ms)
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
}
