//! Primitives pures de synchronisation P2P :
//! - Codec de tickets de salon (`RoomTicket`)
//! - Estimation d'offset sur horloge monotone (`Instant`, jamais `SystemTime`)
//! - Démarrage planifié adapté au RTT maximal
//! - Détection de dérive Heartbeat (> 100 ms)

use std::collections::VecDeque;
use std::str::FromStr;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context, Result};
use iroh::EndpointId;
use iroh_gossip::TopicId;
use serde::{Deserialize, Serialize};

const TICKET_PREFIX: &str = "vinyl1:";
const MAX_CLOCK_SAMPLES: usize = 5;
pub const HEARTBEAT_DRIFT_THRESHOLD_MS: u64 = 100;

/// Ticket de salon auto-portant permettant de rejoindre un salon P2P Iroh sans VPS.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomTicket {
    pub topic: [u8; 32],
    pub host_id: String,
    pub room_name: String,
}

impl RoomTicket {
    pub fn new(topic: TopicId, host_id: EndpointId, room_name: String) -> Self {
        Self {
            topic: *topic.as_bytes(),
            host_id: host_id.to_string(),
            room_name,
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
        // Valide que le host_id est bien parsable comme EndpointId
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

    /// Temps monotone local en millisecondes depuis le démarrage de la session.
    pub fn local_now_ms(&self) -> u64 {
        self.epoch.elapsed().as_millis() as u64
    }

    pub fn next_ping_seq(&mut self) -> u64 {
        let seq = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);
        seq
    }

    /// Enregistre un échange `Ping`/`Pong` (algorithme NTP sur horloges monotones)
    /// et conserve une fenêtre glissante des 5 derniers échantillons.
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

    /// Retourne l'échantillon au RTT minimal (filtre le jitter réseau).
    pub fn best_sample(&self) -> Option<ClockSample> {
        self.samples.iter().copied().min_by_key(|s| s.rtt_ms)
    }

    /// Offset estimé (ms) : `host_ms ≈ local_ms + offset_ms`.
    pub fn estimated_offset_ms(&self) -> i64 {
        self.best_sample().map(|s| s.offset_ms).unwrap_or(0)
    }

    /// Estime l'instant courant côté hôte (ms).
    pub fn estimated_host_now_ms(&self) -> u64 {
        let local = self.local_now_ms() as i64;
        (local + self.estimated_offset_ms()).max(0) as u64
    }

    /// Calcule côté hôte un instant de démarrage planifié avec marge dynamique adaptée au RTT max.
    pub fn compute_scheduled_start_ms(&self, max_peer_rtt_ms: u64) -> u64 {
        let margin_ms = max_peer_rtt_ms.saturating_mul(2).clamp(250, 2_000);
        self.local_now_ms().saturating_add(margin_ms)
    }

    /// Convertit un `host_start_at_ms` reçu de l'hôte en délai local avant démarrage (`Duration`).
    /// Retourne `Duration::ZERO` si l'instant est déjà atteint.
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
        let ticket = RoomTicket::new(topic, host_id, "Salon Vinyl".to_string());

        let encoded = ticket.encode().expect("encode ticket");
        assert!(encoded.starts_with(TICKET_PREFIX));

        let decoded = RoomTicket::decode(&encoded).expect("decode ticket");
        assert_eq!(decoded, ticket);
        assert_eq!(decoded.host_endpoint_id().expect("host id"), host_id);
        assert_eq!(decoded.topic_id(), topic);

        assert!(RoomTicket::decode("invalid-ticket").is_err());
    }

    #[test]
    fn monotonic_clock_selects_min_rtt_sample_ignoring_jitter() {
        let mut clock = MonotonicClockSync::new();
        // Vrai offset = +5000 ms (host = local + 5000)
        // Échantillon 1 : gros jitter asymétrique (RTT 220ms)
        clock.record_pong(1000, 6200, 6202, 1222);
        // Échantillon 2 : propre et symétrique (RTT 20ms) -> offset exact = 5000
        clock.record_pong(2000, 7010, 7010, 2020);
        // Échantillon 3 : jitter (RTT 140ms)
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
