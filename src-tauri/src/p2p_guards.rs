//! Garde-fous réseau P2P :
//! - Plafond de taille des payloads Gossip avant désérialisation JSON (512 Ko)
//! - Vérification d'appartenance au salon sur `PlayRequest`
//! - Rate-limit par pair à fenêtre glissante avec nettoyage des entrées expirées
//! - Plafond de concurrence pour les téléchargements `yt-dlp` côté hôte
//! - Liste blanche stricte des URLs de pochettes (`cover_url`)

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::time::{Duration, Instant};

use url::{Host, Url};

use crate::room::{GossipMessage, PeerId, PeerInfo, PlaybackState};

/// Temps laissé à chacun pour se dire prêt ou annoncer qu'il reçoit le morceau.
const READY_GRACE: Duration = Duration::from_secs(5);
/// Attente de ceux qui reçoivent, même si leur réception n'avance pas.
const READY_WAIT: Duration = Duration::from_secs(15);
/// Attente maximale, tant qu'une réception avance (gros fichier, connexion moyenne).
const READY_MAX_WAIT: Duration = Duration::from_secs(30);
/// Sans nouvel octet pendant cette durée, une réception n'avance plus.
const READY_STALL: Duration = Duration::from_secs(5);

/// Attente, côté hôte, des membres qui reçoivent encore le morceau actif.
#[derive(Default)]
pub struct ReadyWait {
    received: BTreeMap<PeerId, u64>,
    advanced_at: Duration,
}

impl ReadyWait {
    /// Vrai si l'hôte, après `waited`, doit lancer le morceau sans attendre davantage.
    /// À appeler régulièrement : l'avancement se mesure d'un appel à l'autre.
    pub fn is_over(&mut self, playback: &PlaybackState, waited: Duration) -> bool {
        for (peer_id, progress) in &playback.downloads {
            let known = self.received.entry(peer_id.clone()).or_default();
            // Une réception reprise après une coupure peut recompter depuis zéro.
            if progress.received_bytes != *known {
                *known = progress.received_bytes;
                self.advanced_at = waited;
            }
        }
        if playback.downloads.is_empty() {
            return waited >= READY_GRACE;
        }
        let advancing = waited.saturating_sub(self.advanced_at) < READY_STALL;
        waited >= READY_MAX_WAIT || (waited >= READY_WAIT && !advancing)
    }
}

/// Longueur maximale autorisée pour une URL de pochette (`cover_url`).
pub const MAX_COVER_URL_LEN: usize = 512;

/// Liste blanche centralisée des hôtes CDN autorisés pour les pochettes distantes (`cover_url`).
pub const ALLOWED_COVER_HOSTS: &[&str] = &[
    "i.ytimg.com",
    "i9.ytimg.com",
    "img.youtube.com",
    "i.scdn.co",
    "image-cdn-ak.spotifycdn.com",
    "image-cdn-fa.spotifycdn.com",
    "i1.sndcdn.com",
    "i2.sndcdn.com",
    "i3.sndcdn.com",
    "i4.sndcdn.com",
    "a1.sndcdn.com",
    "lh3.googleusercontent.com",
];

/// Valide et sanitise une URL de pochette distante (`cover_url`).
///
/// Rejette (`None`) toute URL :
/// - vide ou dépassant `MAX_COVER_URL_LEN` (512 caractères),
/// - contenant des caractères de contrôle (dont NUL, CR, LF),
/// - utilisant un schéma autre que `https`,
/// - contenant des identifiants intégrés (`user:pass@`),
/// - ciblant une adresse IP littérale ou un port non standard,
/// - dont l'hôte exact en minuscules n'appartient pas à `ALLOWED_COVER_HOSTS`.
pub fn sanitize_cover_url(raw: &str) -> Option<String> {
    if raw.chars().any(|c| c.is_control()) {
        return None;
    }

    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().count() > MAX_COVER_URL_LEN {
        return None;
    }

    let parsed = Url::parse(trimmed).ok()?;
    if parsed.scheme() != "https" {
        return None;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }
    if parsed.port().is_some() {
        return None;
    }

    let host = match parsed.host() {
        Some(Host::Domain(domain)) => domain.to_ascii_lowercase(),
        _ => return None,
    };

    if !ALLOWED_COVER_HOSTS.contains(&host.as_str()) {
        return None;
    }

    let normalized = parsed.to_string();
    if normalized.chars().count() > MAX_COVER_URL_LEN {
        return None;
    }

    Some(normalized)
}

/// Variante utilitaire de [`sanitize_cover_url`] opérant directement sur `Option<String>`.
pub fn sanitize_cover_url_option(raw: Option<String>) -> Option<String> {
    raw.as_deref().and_then(sanitize_cover_url)
}

/// Taille maximale d'un message `iroh-gossip`, à l'envoi comme à la réception (512 Ko).
/// Suffit pour l'état complet d'un salon avec une file pleine (`MAX_QUEUE_LEN`).
pub const MAX_GOSSIP_PAYLOAD_BYTES: usize = 512 * 1024;

/// Nombre maximal de requêtes `PlayRequest` acceptées par pair sur la fenêtre glissante.
pub const PLAY_REQUEST_MAX_PER_WINDOW: usize = 3;

/// Durée de la fenêtre glissante du rate-limiter `PlayRequest`.
pub const PLAY_REQUEST_WINDOW: Duration = Duration::from_secs(10);

/// Nombre maximal de téléchargements `yt-dlp` simultanés côté hôte.
pub const MAX_CONCURRENT_YTDLP_DOWNLOADS: usize = 2;

/// Vérifie la taille d'un payload Gossip brut **avant** désérialisation JSON.
pub fn decode_gossip_payload(payload: &[u8]) -> Result<GossipMessage, &'static str> {
    if payload.len() > MAX_GOSSIP_PAYLOAD_BYTES {
        return Err("Payload gossip trop volumineux");
    }
    serde_json::from_slice::<GossipMessage>(payload).map_err(|_| "Message gossip invalide")
}

/// Vérifie qu'une requête `PlayRequest` provient d'un membre actuel du salon.
///
/// Note transport (`iroh-gossip` 0.103) :
/// `Message::delivered_from` est l'`EndpointId` authentifié au niveau QUIC du dernier pair
/// ayant relayé le message (et non une signature cryptographique de l'auteur d'origine en
/// multi-saut). Vérifier à la fois que `requester_id` et `delivered_from` appartiennent aux
/// membres enregistrés (`room.peers`) empêche tout pair extérieur au salon d'injecter un
/// `PlayRequest` tout en préservant le routage multi-saut entre membres légitimes.
pub fn is_authorized_play_request(
    peers: &BTreeMap<PeerId, PeerInfo>,
    requester_id: &str,
    delivered_from: &str,
) -> bool {
    !requester_id.is_empty()
        && !delivered_from.is_empty()
        && peers.contains_key(requester_id)
        && peers.contains_key(delivered_from)
}

/// Rate-limiter par pair à fenêtre glissante pour les requêtes `PlayRequest`.
#[derive(Debug)]
pub struct PlayRequestRateLimiter {
    max_requests: usize,
    window: Duration,
    entries: HashMap<String, VecDeque<Instant>>,
}

impl Default for PlayRequestRateLimiter {
    fn default() -> Self {
        Self::new(PLAY_REQUEST_MAX_PER_WINDOW, PLAY_REQUEST_WINDOW)
    }
}

impl PlayRequestRateLimiter {
    pub fn new(max_requests: usize, window: Duration) -> Self {
        Self {
            max_requests,
            window,
            entries: HashMap::new(),
        }
    }

    /// Supprime toutes les horodatations expirées et retire les pairs sans entrée active.
    pub fn prune_expired(&mut self, now: Instant) {
        let window = self.window;
        self.entries.retain(|_, timestamps| {
            while let Some(&oldest) = timestamps.front() {
                if now.saturating_duration_since(oldest) >= window {
                    timestamps.pop_front();
                } else {
                    break;
                }
            }
            !timestamps.is_empty()
        });
    }

    /// Enregistre une requête pour `peer_id` à l'instant `now` si le quota n'est pas dépassé.
    /// Retourne `true` si la requête est autorisée, `false` si elle est limitée.
    pub fn check_and_record(&mut self, peer_id: &str, now: Instant) -> bool {
        self.prune_expired(now);
        let history = self.entries.entry(peer_id.to_string()).or_default();
        if history.len() >= self.max_requests {
            return false;
        }
        history.push_back(now);
        true
    }

    /// Réinitialise l'ensemble des compteurs (changement ou fermeture de salon).
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    #[cfg(test)]
    pub fn tracked_peers(&self) -> usize {
        self.entries.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::room::DownloadProgress;

    #[test]
    fn oversized_gossip_payload_is_rejected_before_json_parsing() {
        let oversized = vec![b' '; MAX_GOSSIP_PAYLOAD_BYTES + 1];
        assert_eq!(
            decode_gossip_payload(&oversized),
            Err("Payload gossip trop volumineux")
        );

        // Un payload valide sous la limite est accepté
        let valid = serde_json::to_vec(&GossipMessage::PeerGoodbye {
            peer_id: "peer-1".to_string(),
        })
        .expect("serialize");
        assert!(valid.len() <= MAX_GOSSIP_PAYLOAD_BYTES);
        assert!(decode_gossip_payload(&valid).is_ok());
    }

    #[test]
    fn rate_limiter_blocks_burst_and_allows_after_window_and_prunes() {
        let window = Duration::from_secs(10);
        let mut limiter = PlayRequestRateLimiter::new(3, window);
        let t0 = Instant::now();

        assert!(limiter.check_and_record("peer-a", t0));
        assert!(limiter.check_and_record("peer-a", t0 + Duration::from_secs(1)));
        assert!(limiter.check_and_record("peer-a", t0 + Duration::from_secs(2)));
        // 4e requête dans la même fenêtre de 10 s -> bloquée
        assert!(!limiter.check_and_record("peer-a", t0 + Duration::from_secs(3)));

        // Un autre pair reste indépendant
        assert!(limiter.check_and_record("peer-b", t0 + Duration::from_secs(3)));
        assert_eq!(limiter.tracked_peers(), 2);

        // Après expiration de la première requête (t0 + 10s), une nouvelle requête passe
        assert!(limiter.check_and_record("peer-a", t0 + Duration::from_secs(10)));

        // Après expiration complète de toutes les fenêtres, la map est nettoyée
        limiter.prune_expired(t0 + Duration::from_secs(25));
        assert_eq!(limiter.tracked_peers(), 0);
    }

    #[test]
    fn play_request_authorization_requires_room_membership() {
        let mut peers = BTreeMap::new();
        peers.insert(
            "peer-a".to_string(),
            PeerInfo {
                id: "peer-a".to_string(),
                name: "Alice".to_string(),
                is_host: false,
            },
        );
        peers.insert(
            "peer-b".to_string(),
            PeerInfo {
                id: "peer-b".to_string(),
                name: "Bob".to_string(),
                is_host: false,
            },
        );

        assert!(is_authorized_play_request(&peers, "peer-a", "peer-a"));
        assert!(is_authorized_play_request(&peers, "peer-a", "peer-b"));
        assert!(!is_authorized_play_request(&peers, "intruder", "peer-a"));
        assert!(!is_authorized_play_request(&peers, "peer-a", "intruder"));
        assert!(!is_authorized_play_request(&peers, "", "peer-a"));
    }

    #[test]
    fn sanitize_cover_url_accepts_allowlisted_https_cdns() {
        let valid_urls = [
            "https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg",
            "https://i9.ytimg.com/vi/abc/maxresdefault.jpg",
            "https://img.youtube.com/vi/abc/0.jpg",
            "https://i.scdn.co/image/ab67616d0000b273abcdef",
            "https://image-cdn-ak.spotifycdn.com/image/ab67616d0000b273",
            "https://image-cdn-fa.spotifycdn.com/image/ab67616d0000b273",
            "https://i1.sndcdn.com/artworks-000123-t500x500.jpg",
            "https://i2.sndcdn.com/artworks-000123-t500x500.jpg",
            "https://i3.sndcdn.com/artworks-000123-t500x500.jpg",
            "https://i4.sndcdn.com/artworks-000123-t500x500.jpg",
            "https://a1.sndcdn.com/images/default_avatar_large.png",
            "https://lh3.googleusercontent.com/abc123=w544-h544",
        ];
        for url in valid_urls {
            assert_eq!(sanitize_cover_url(url), Some(url.to_string()), "should allow {url}");
        }

        // Hôte en majuscules normalisé en minuscules
        assert_eq!(
            sanitize_cover_url("https://I.YTIMG.COM/vi/abc/hqdefault.jpg"),
            Some("https://i.ytimg.com/vi/abc/hqdefault.jpg".to_string())
        );
    }

    #[test]
    fn sanitize_cover_url_rejects_malicious_and_disallowed_urls() {
        let too_long = format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", "a".repeat(500));
        let invalid_urls = [
            "",
            "   ",
            "https://evil.com/pixel.png",
            "https://evil.com/?q=i.ytimg.com",
            "https://evil.com/i.ytimg.com/vi/abc/hqdefault.jpg",
            "https://i.ytimg.com.evil.com/vi/abc/hqdefault.jpg",
            "http://i.ytimg.com/vi/abc/hqdefault.jpg",
            "data:image/png;base64,iVBORw0KGgo=",
            "javascript:alert(1)",
            "file:///etc/passwd",
            "https://user:pass@i.ytimg.com/vi/abc/hqdefault.jpg",
            "https://user@i.ytimg.com/vi/abc/hqdefault.jpg",
            "https://127.0.0.1/pixel.png",
            "https://[::1]/pixel.png",
            "https://i.ytimg.com:8443/vi/abc/hqdefault.jpg",
            "https://i.ytimg.com/vi/abc/hqdefault.jpg\n",
            "https://i.ytimg.com/vi/abc\0/hqdefault.jpg",
            too_long.as_str(),
        ];

        for url in invalid_urls {
            assert_eq!(sanitize_cover_url(url), None, "should reject {url:?}");
        }
    }

    #[test]
    fn host_waits_for_members_still_receiving_but_not_forever() {
        let secs = Duration::from_secs;
        // Personne ne reçoit : 5 secondes, comme avec un membre en 0.2.0.
        let nobody = PlaybackState::default();
        assert!(!ReadyWait::default().is_over(&nobody, secs(4)));
        assert!(ReadyWait::default().is_over(&nobody, secs(5)));

        // Rien n'arrive : 15 secondes.
        let mut wait = ReadyWait::default();
        assert!(!wait.is_over(&receiving(&[("ami", 0)]), secs(14)));
        assert!(wait.is_over(&receiving(&[("ami", 0)]), secs(15)));
    }

    #[test]
    fn host_waits_up_to_30_seconds_while_a_transfer_advances() {
        let mut wait = ReadyWait::default();
        for second in 1..30 {
            let playback = receiving(&[("ami", second * 1_000_000), ("bloqué", 5)]);
            assert!(!wait.is_over(&playback, Duration::from_secs(second)), "{second} s");
        }
        let playback = receiving(&[("ami", 30_000_000), ("bloqué", 5)]);
        assert!(wait.is_over(&playback, Duration::from_secs(30)));
    }

    #[test]
    fn host_stops_waiting_when_the_transfer_stalls() {
        let secs = Duration::from_secs;
        let mut wait = ReadyWait::default();
        assert!(!wait.is_over(&receiving(&[("ami", 10)]), secs(17)));
        assert!(!wait.is_over(&receiving(&[("ami", 10)]), secs(21)));
        assert!(wait.is_over(&receiving(&[("ami", 10)]), secs(22)));

        // Coupée puis reprise depuis zéro : elle avance.
        let mut wait = ReadyWait::default();
        assert!(!wait.is_over(&receiving(&[("ami", 900)]), secs(10)));
        assert!(!wait.is_over(&receiving(&[("ami", 20)]), secs(16)));

        // Le dernier à recevoir a fini, ou est parti : plus personne à attendre.
        let mut wait = ReadyWait::default();
        assert!(!wait.is_over(&receiving(&[("ami", 10)]), secs(17)));
        assert!(wait.is_over(&receiving(&[]), secs(18)));
    }

    fn receiving(members: &[(&str, u64)]) -> PlaybackState {
        let progress = |received_bytes| DownloadProgress { received_bytes, total_bytes: 0 };
        PlaybackState {
            downloads: members.iter().map(|(id, n)| (id.to_string(), progress(*n))).collect(),
            ..PlaybackState::default()
        }
    }
}
