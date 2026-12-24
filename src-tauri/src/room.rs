//! Room Manager — État autoritaire du salon, file d'attente, votes, quorum,
//! mot de passe privé, Host Failover déterministe et protocole Gossip.

use std::collections::{BTreeMap, HashSet, VecDeque};

use argon2::password_hash::rand_core::OsRng;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::p2p_guards::sanitize_cover_url_option;
use crate::song_names::Song;
use crate::ytdlp::is_media_url;

/// Identifiant de pair logique (adossé à l'`EndpointId` Iroh).
pub type PeerId = String;

/// Identifiant unique d'un morceau dans la file d'attente.
pub type TrackId = Uuid;

/// Taille maximale autorisée de la file d'attente d'un salon.
pub const MAX_QUEUE_LEN: usize = 100;

/// Longueur maximale (en caractères) du titre, de l'artiste et du pseudo d'un morceau.
pub const MAX_TRACK_TEXT_CHARS: usize = 200;

/// Calcule un hash Argon2id avec un sel aléatoire unique pour protéger un salon privé.
pub fn hash_room_password(password: &str) -> Result<String, String> {
    let salt = SaltString::generate(&mut OsRng);
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, Params::default());
    argon2
        .hash_password(password.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|_| "Impossible de sécuriser le mot de passe du salon.".to_string())
}

/// Vérifie un mot de passe candidat contre un hash Argon2id en temps constant.
pub fn verify_room_password(stored_hash: &str, candidate_password: &str) -> bool {
    let Ok(parsed_hash) = PasswordHash::new(stored_hash) else {
        return false;
    };
    if parsed_hash.algorithm != Algorithm::Argon2id.ident() {
        return false;
    }
    Argon2::default()
        .verify_password(candidate_password.as_bytes(), &parsed_hash)
        .is_ok()
}

/// Provenance d'un morceau dans le salon.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackSource {
    LocalFile,
    YouTube,
    SoundCloud,
    SpotifyResolved,
}

/// Format audio réel détecté (via `symphonia` ou métadonnées `yt-dlp`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioFormat {
    Flac,
    Wav,
    Aiff,
    Alac,
    Mp3,
    OggVorbis,
    Opus,
    Aac,
    Unknown,
}

impl AudioFormat {
    /// Retourne `true` uniquement pour les formats strictement sans perte.
    pub const fn is_lossless(self) -> bool {
        matches!(self, Self::Flac | Self::Wav | Self::Aiff | Self::Alac)
    }

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Flac => "FLAC",
            Self::Wav => "WAV",
            Self::Aiff => "AIFF",
            Self::Alac => "ALAC",
            Self::Mp3 => "MP3",
            Self::OggVorbis => "OGG",
            Self::Opus => "OPUS",
            Self::Aac => "AAC",
            Self::Unknown => "AUDIO",
        }
    }
}

/// Qualité audio réelle d'un morceau.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioQuality {
    pub format: AudioFormat,
    pub sample_rate_hz: Option<u32>,
    pub bit_depth: Option<u16>,
    pub bitrate_kbps: Option<u32>,
    pub is_lossless: bool,
}

impl AudioQuality {
    pub fn new(
        format: AudioFormat,
        sample_rate_hz: Option<u32>,
        bit_depth: Option<u16>,
        bitrate_kbps: Option<u32>,
    ) -> Self {
        Self {
            format,
            sample_rate_hz,
            bit_depth,
            bitrate_kbps,
            is_lossless: format.is_lossless(),
        }
    }

    pub fn badge_label(&self, source: &TrackSource) -> String {
        if self.format.is_lossless() {
            let mut label = format!("LOSSLESS {}", self.format.short_label());
            if let Some(sr) = self.sample_rate_hz {
                if sr % 1000 == 0 {
                    label.push_str(&format!(" {}kHz", sr / 1000));
                } else {
                    label.push_str(&format!(" {:.1}kHz", sr as f64 / 1000.0));
                }
            }
            return label;
        }

        match source {
            TrackSource::YouTube => "YOUTUBE".to_string(),
            TrackSource::SoundCloud => "SOUNDCLOUD".to_string(),
            TrackSource::SpotifyResolved => "SPOTIFY → YT".to_string(),
            TrackSource::LocalFile => {
                let mut label = self.format.short_label().to_string();
                if let Some(kbps) = self.bitrate_kbps {
                    label.push_str(&format!(" {kbps}k"));
                }
                label
            }
        }
    }
}

/// Attente maximale entre le tour d'une personne et le début de son live.
pub const MAX_LIVE_DELAY_SECS: u16 = 60;

/// Direct joué par un membre, à la place d'un fichier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Live {
    /// Temps laissé à la personne pour se préparer, à partir du début de son tour.
    #[serde(default)]
    pub delay_secs: u16,
}

/// Représentation complète d'un morceau dans le salon.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    pub id: TrackId,
    pub title: String,
    pub artist: String,
    pub duration_ms: u64,
    pub source: TrackSource,
    pub quality: AudioQuality,
    /// Artiste, titre et album donnés par YouTube Music ou le fichier. Absent dans le doute.
    #[serde(default)]
    pub song: Option<Song>,
    /// Lien YouTube, SoundCloud ou Spotify d'origine, pour pouvoir remettre le morceau.
    #[serde(default)]
    pub source_url: Option<String>,
    pub cover_url: Option<String>,
    #[serde(default)]
    pub cover_hash: Option<String>,
    #[serde(default)]
    pub cover_ext: Option<String>,
    pub blob_hash: Option<String>,
    pub file_ext: Option<String>,
    /// Direct de `added_by`. Une ancienne version n'y voit qu'un morceau sans fichier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live: Option<Live>,
    pub added_by: PeerId,
    pub added_by_name: String,
}

impl Track {
    /// Direct de `performer_name`, à placer dans la queue comme un morceau.
    pub fn new_live(performer_id: PeerId, performer_name: String, delay_secs: u16) -> Self {
        Self {
            id: Uuid::new_v4(),
            title: "Live".to_string(),
            artist: performer_name.clone(),
            duration_ms: 0,
            source: TrackSource::LocalFile,
            quality: AudioQuality::new(AudioFormat::Flac, None, None, None),
            song: None,
            source_url: None,
            cover_url: None,
            cover_hash: None,
            cover_ext: None,
            blob_hash: None,
            file_ext: None,
            live: Some(Live { delay_secs }),
            added_by: performer_id,
            added_by_name: performer_name,
        }
    }

    pub fn badge_label(&self) -> String {
        match self.live {
            Some(_) => "LIVE".to_string(),
            None => self.quality.badge_label(&self.source),
        }
    }

    /// Un direct reçu d'un pair ne doit ni attendre sans fin ni désigner un fichier.
    pub fn sanitize_live(&mut self) {
        if let Some(live) = &mut self.live {
            live.delay_secs = live.delay_secs.min(MAX_LIVE_DELAY_SECS);
            self.blob_hash = None;
            self.duration_ms = 0;
        }
    }

    /// Borne les textes affichés, pour qu'une file pleine tienne toujours dans un message Gossip.
    pub fn clamp_text(&mut self) {
        let song = self.song.as_mut();
        let song = song.into_iter().flat_map(|song| {
            [&mut song.artist, &mut song.title].into_iter().chain(&mut song.album)
        });
        for text in [&mut self.title, &mut self.artist, &mut self.added_by_name].into_iter().chain(song) {
            if text.chars().count() > MAX_TRACK_TEXT_CHARS || text.contains(char::is_control) {
                *text = text
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(MAX_TRACK_TEXT_CHARS)
                    .collect();
            }
        }
    }

    /// Écarte tout lien d'origine que `!play` n'accepterait pas.
    pub fn sanitize_source_url(&mut self) {
        self.source_url = self.source_url.take().filter(|url| is_media_url(url));
    }

    /// Sanitise `cover_url` selon la liste blanche CDN ; remplace toute URL invalide par `None`.
    pub fn sanitize_cover_url(&mut self) {
        self.cover_url = sanitize_cover_url_option(self.cover_url.take());
    }

    /// Sanitise `cover_hash` et `cover_ext` (`jpg`, `png`, `webp` uniquement).
    pub fn sanitize_cover_blob(&mut self) {
        let valid_ext = self
            .cover_ext
            .as_deref()
            .and_then(|ext| crate::cover_art::sanitize_cover_ext(ext).ok())
            .map(str::to_string);
        let valid_hash = self
            .cover_hash
            .as_deref()
            .map(str::trim)
            .filter(|h| !h.is_empty() && h.len() <= 128 && !h.chars().any(|c| c.is_control()))
            .map(str::to_string);

        match (valid_hash, valid_ext) {
            (Some(hash), Some(ext)) => {
                self.cover_hash = Some(hash);
                self.cover_ext = Some(ext);
            }
            _ => {
                self.cover_hash = None;
                self.cover_ext = None;
            }
        }
    }
}

/// Pair connecté au salon.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerInfo {
    pub id: PeerId,
    pub name: String,
    pub is_host: bool,
}

/// Statut de lecture du salon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackStatus {
    #[default]
    Idle,
    Buffering,
    Playing,
    Paused,
}

/// État courant de la lecture synchronisée.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PlaybackState {
    pub status: PlaybackStatus,
    pub current_track: Option<Track>,
    pub position_ms: u64,
    pub host_start_at_ms: Option<u64>,
    pub ready_peers: HashSet<PeerId>,
    /// Membres qui reçoivent encore le morceau actif.
    #[serde(default)]
    pub downloads: BTreeMap<PeerId, DownloadProgress>,
    /// Vrai si un membre prêt reçoit encore le morceau : les messages lui arrivent en retard.
    /// Ne concerne que l'hôte.
    #[serde(skip)]
    pub ready_while_receiving: bool,
    /// Temps restant avant le début d'un live. Calculé pour l'interface, 0 sur le réseau.
    #[serde(default)]
    pub starts_in_ms: u64,
}

impl PlaybackState {
    /// Morceau en cours, si c'est un direct.
    pub fn current_live(&self) -> Option<&Track> {
        self.current_track.as_ref().filter(|track| track.live.is_some())
    }
}

/// Avancement de la réception d'un morceau.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DownloadProgress {
    pub received_bytes: u64,
    /// 0 tant que la taille du fichier n'est pas connue.
    pub total_bytes: u64,
}

/// Ordre de passage des morceaux, choisi par l'hôte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueueMode {
    /// Un morceau par membre à tour de rôle, dans l'ordre d'entrée dans le salon.
    #[default]
    TakeTurns,
    /// Ordre d'ajout, que l'hôte peut changer librement.
    Free,
}

impl QueueMode {
    /// Un hôte d'une version antérieure ne précise rien : sa file suit l'ordre d'ajout.
    fn of_older_host() -> Self {
        Self::Free
    }
}

/// Modification de la file demandée par un membre.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum QueueEdit {
    Remove { track_id: TrackId },
    /// Avance ou recule le morceau d'un rang parmi ceux que le membre peut déplacer.
    Move { track_id: TrackId, earlier: bool },
}

/// État autoritaire complet du salon, synchronisé vers les invités et reflété dans Zustand.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RoomState {
    pub room_name: String,
    pub host_id: PeerId,
    pub local_peer_id: PeerId,
    pub is_host: bool,
    #[serde(default)]
    pub is_public: bool,
    #[serde(default)]
    pub requires_password: bool,
    pub peers: BTreeMap<PeerId, PeerInfo>,
    /// Prochains morceaux, toujours dans leur ordre de passage réel.
    pub queue: VecDeque<Track>,
    #[serde(default = "QueueMode::of_older_host")]
    pub queue_mode: QueueMode,
    /// Membres dans leur ordre d'entrée. Un membre parti y reste tant qu'il a des morceaux.
    #[serde(default)]
    pub turn_order: Vec<PeerId>,
    pub playback: PlaybackState,
    pub skip_vote_track_id: Option<TrackId>,
    pub skip_votes: HashSet<PeerId>,
}

impl RoomState {
    /// Quorum de majorité stricte : `(peers.len() / 2) + 1`, incluant l'hôte.
    pub fn skip_quorum(&self) -> usize {
        if self.peers.is_empty() {
            1
        } else {
            (self.peers.len() / 2) + 1
        }
    }

    /// Retourne `true` si tous les pairs connectés ont validé le Ready Check.
    pub fn all_peers_ready(&self) -> bool {
        !self.peers.is_empty()
            && self
                .peers
                .keys()
                .all(|peer_id| self.playback.ready_peers.contains(peer_id))
    }
}

/// Résultat d'une demande `!skip`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SkipOutcome {
    NoActiveTrack,
    UnknownPeer,
    StaleTrack {
        expected: TrackId,
        received: TrackId,
    },
    AlreadyVoted {
        votes: usize,
        required: usize,
    },
    VoteRecorded {
        track_id: TrackId,
        votes: usize,
        required: usize,
    },
    OwnerSkip {
        skipped_track: Track,
        next_track: Option<Track>,
    },
    VotePassed {
        votes: usize,
        required: usize,
        skipped_track: Track,
        next_track: Option<Track>,
    },
}

/// Résultat de la déconnexion d'un pair (incluant une éventuelle migration d'hôte).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DisconnectOutcome {
    UnknownPeer,
    PeerRemoved {
        peer: PeerInfo,
        remaining_votes: usize,
        required_votes: usize,
        new_host: Option<PeerInfo>,
    },
    PeerRemovedAndSkipped {
        peer: PeerInfo,
        votes: usize,
        required: usize,
        skipped_track: Track,
        next_track: Option<Track>,
        new_host: Option<PeerInfo>,
    },
}

/// Messages échangés sur le topic `iroh-gossip` du salon.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum GossipMessage {
    /// Présentation d'un membre déjà admis par l'hôte. Ne transporte jamais de mot de passe.
    PeerHello {
        peer: PeerInfo,
    },
    PeerGoodbye {
        peer_id: PeerId,
    },
    StateSync {
        state: RoomState,
    },
    Chat {
        id: Uuid,
        sender_id: PeerId,
        sender_name: String,
        content: String,
    },
    PlayRequest {
        requester_id: PeerId,
        requester_name: String,
        query: String,
    },
    TrackAdded {
        track: Track,
    },
    TrackCoverUpdated {
        track_id: TrackId,
        cover_hash: String,
        cover_ext: String,
    },
    VoteSkip {
        requester_id: PeerId,
        track_id: TrackId,
    },
    /// Demande d'un invité : seul l'hôte la traite, après vérification des droits.
    QueueEdit {
        requester_id: PeerId,
        edit: QueueEdit,
    },
    Pause {
        requester_id: PeerId,
        position_ms: u64,
    },
    Resume {
        requester_id: PeerId,
        position_ms: u64,
        host_start_at_ms: u64,
    },
    Seek {
        requester_id: PeerId,
        position_ms: u64,
        host_start_at_ms: u64,
    },
    ReadyForTrack {
        peer_id: PeerId,
        track_id: TrackId,
        /// Prêt grâce à une avance suffisante : la réception continue.
        #[serde(default)]
        receiving: bool,
    },
    /// Envoyé chaque seconde par un membre qui reçoit le morceau actif : l'hôte l'attend.
    TrackProgress {
        peer_id: PeerId,
        track_id: TrackId,
        progress: DownloadProgress,
    },
    StartPlayback {
        track_id: TrackId,
        host_start_at_ms: u64,
        position_ms: u64,
    },
    Heartbeat {
        track_id: TrackId,
        position_ms: u64,
        host_now_ms: u64,
        is_playing: bool,
    },
    ClockPing {
        sender_id: PeerId,
        seq: u64,
        client_send_ms: u64,
        /// Meilleur aller-retour mesuré par l'invité : l'hôte en déduit sa marge de démarrage.
        #[serde(default)]
        rtt_ms: Option<u64>,
    },
    ClockPong {
        target_id: PeerId,
        seq: u64,
        client_send_ms: u64,
        host_recv_ms: u64,
        host_send_ms: u64,
    },
}

/// Gestionnaire autoritaire du salon.
#[derive(Debug, Default)]
pub struct RoomManager {
    state: RoomState,
}

impl RoomManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Initialise un nouveau salon en tant qu'hôte (privé ou public, mot de passe optionnel).
    pub fn create_room_with_options(
        room_name: String,
        host_id: PeerId,
        host_name: String,
        is_public: bool,
        requires_password: bool,
    ) -> Self {
        let mut peers = BTreeMap::new();
        peers.insert(
            host_id.clone(),
            PeerInfo {
                id: host_id.clone(),
                name: host_name,
                is_host: true,
            },
        );
        Self {
            state: RoomState {
                room_name,
                host_id: host_id.clone(),
                local_peer_id: host_id.clone(),
                is_host: true,
                is_public,
                requires_password,
                peers,
                queue: VecDeque::new(),
                queue_mode: QueueMode::default(),
                turn_order: vec![host_id.clone()],
                playback: PlaybackState::default(),
                skip_vote_track_id: None,
                skip_votes: HashSet::new(),
            },
        }
    }

    /// Raccourci rétro-compatible pour créer un salon privé sans mot de passe.
    pub fn create_room(room_name: String, host_id: PeerId, host_name: String) -> Self {
        Self::create_room_with_options(room_name, host_id, host_name, false, false)
    }

    /// Initialise un gestionnaire côté invité avant réception du premier `StateSync`.
    pub fn join_room(local_peer_id: PeerId) -> Self {
        Self {
            state: RoomState {
                local_peer_id,
                is_host: false,
                ..RoomState::default()
            },
        }
    }

    pub fn state(&self) -> &RoomState {
        &self.state
    }

    /// Applique un `StateSync` autoritaire reçu de l'hôte tout en préservant l'identité locale.
    pub fn apply_state_sync(&mut self, mut remote: RoomState) {
        let local_id = self.state.local_peer_id.clone();
        remote.is_host = !local_id.is_empty() && remote.host_id == local_id;
        // L'hôte peut ne pas encore nous connaître : on garde notre propre fiche.
        if let Some(local_peer) = self.state.peers.get(&local_id) {
            remote
                .peers
                .entry(local_id.clone())
                .or_insert_with(|| local_peer.clone());
        }
        remote.local_peer_id = local_id;
        remote.queue.truncate(MAX_QUEUE_LEN);
        if let Some(track) = remote.playback.current_track.as_mut() {
            track.sanitize_source_url();
            track.sanitize_cover_url();
            track.sanitize_cover_blob();
            track.sanitize_live();
        }
        for track in &mut remote.queue {
            track.sanitize_source_url();
            track.sanitize_cover_url();
            track.sanitize_cover_blob();
            track.sanitize_live();
        }
        self.state = remote;
    }

    /// Ajoute ou met à jour un pair dans le salon.
    pub fn upsert_peer(&mut self, peer: PeerInfo) {
        if !self.state.turn_order.contains(&peer.id) {
            self.state.turn_order.push(peer.id.clone());
        }
        self.state.peers.insert(peer.id.clone(), peer);
    }

    /// Indique si la file d'attente a atteint sa capacité maximale.
    pub fn is_queue_full(&self) -> bool {
        self.state.playback.current_track.is_some() && self.state.queue.len() >= MAX_QUEUE_LEN
    }

    /// Passe au suivant uniquement si `finished_id` est toujours le morceau actif.
    pub fn advance_if_current(&mut self, finished_id: TrackId) -> bool {
        let is_current = self
            .state
            .playback
            .current_track
            .as_ref()
            .is_some_and(|t| t.id == finished_id);
        if is_current {
            self.advance_track();
        }
        is_current
    }

    /// Ajoute un morceau à la file d'attente (refuse au-delà de `MAX_QUEUE_LEN`).
    pub fn enqueue_track(&mut self, mut track: Track) -> Result<bool, &'static str> {
        track.clamp_text();
        track.sanitize_source_url();
        track.sanitize_cover_url();
        track.sanitize_cover_blob();
        track.sanitize_live();
        if self.state.playback.current_track.is_none() {
            self.activate_track(track);
            Ok(true)
        } else if self.state.queue.len() >= MAX_QUEUE_LEN {
            Err("La queue est pleine.")
        } else {
            self.state.queue.push_back(track);
            self.arrange_queue();
            Ok(false)
        }
    }

    /// Change l'ordre de passage. Le mode libre part de la file telle qu'elle est affichée.
    pub fn set_queue_mode(&mut self, mode: QueueMode) {
        self.state.queue_mode = mode;
        self.arrange_queue();
    }

    /// Applique une modification de la file si `requester_id` en a le droit.
    ///
    /// Chacun retire ses morceaux et les réordonne entre eux, sans toucher au rang des autres.
    /// L'hôte retire tous les morceaux, et les déplace tous en mode libre.
    pub fn edit_queue(&mut self, requester_id: &PeerId, edit: QueueEdit) -> bool {
        if !self.state.peers.contains_key(requester_id) {
            return false;
        }
        let is_host = *requester_id == self.state.host_id;
        let moves_all = is_host && self.state.queue_mode == QueueMode::Free;
        let queue = &mut self.state.queue;
        let (QueueEdit::Remove { track_id } | QueueEdit::Move { track_id, .. }) = edit;
        let Some(index) = queue.iter().position(|t| t.id == track_id) else {
            return false;
        };
        let is_own = queue[index].added_by == *requester_id;

        match edit {
            QueueEdit::Remove { .. } => {
                if !is_own && !is_host {
                    return false;
                }
                queue.remove(index);
                self.arrange_queue();
            }
            QueueEdit::Move { earlier, .. } => {
                if !is_own && !moves_all {
                    return false;
                }
                let can_swap = |i: &usize| moves_all || queue[*i].added_by == *requester_id;
                let target = if earlier {
                    (0..index).rev().find(can_swap)
                } else {
                    (index + 1..queue.len()).find(can_swap)
                };
                let Some(target) = target else {
                    return false;
                };
                queue.swap(index, target);
            }
        }
        true
    }

    /// Oublie les membres partis sans morceau restant puis, en mode « chacun son tour »,
    /// range la file : le tour reprend après l'auteur du morceau en cours.
    fn arrange_queue(&mut self) {
        let RoomState {
            peers,
            queue,
            queue_mode,
            turn_order,
            playback,
            ..
        } = &mut self.state;
        let current_owner = playback.current_track.as_ref().map(|t| &t.added_by);
        let owners: Vec<&PeerId> = current_owner
            .into_iter()
            .chain(queue.iter().map(|t| &t.added_by))
            .collect();
        turn_order.retain(|id| peers.contains_key(id) || owners.contains(&id));
        for owner in owners {
            if !turn_order.contains(owner) {
                turn_order.push(owner.clone());
            }
        }
        if *queue_mode != QueueMode::TakeTurns {
            return;
        }

        let first = current_owner
            .and_then(|owner| turn_order.iter().position(|id| id == owner))
            .map_or(0, |index| index + 1);
        let mut waiting: BTreeMap<PeerId, VecDeque<Track>> = BTreeMap::new();
        for track in queue.drain(..) {
            waiting
                .entry(track.added_by.clone())
                .or_default()
                .push_back(track);
        }
        for owner in turn_order.iter().cycle().skip(first) {
            if waiting.is_empty() {
                break;
            }
            if let Some(tracks) = waiting.get_mut(owner) {
                queue.extend(tracks.pop_front());
                if tracks.is_empty() {
                    waiting.remove(owner);
                }
            }
        }
    }

    /// Met à jour `cover_hash` et `cover_ext` d'un morceau existant (actif ou en file)
    /// uniquement s'il ne possède pas déjà de pochette (`cover_hash` et `cover_url` absents).
    pub fn update_track_cover(
        &mut self,
        track_id: TrackId,
        cover_hash: String,
        cover_ext: String,
    ) -> Option<Track> {
        let valid_ext = crate::cover_art::sanitize_cover_ext(&cover_ext).ok()?.to_string();
        let trimmed_hash = cover_hash.trim();
        if trimmed_hash.is_empty()
            || trimmed_hash.len() > 128
            || trimmed_hash.chars().any(|c| c.is_control())
        {
            return None;
        }
        let valid_hash = trimmed_hash.to_string();

        if let Some(current) = self.state.playback.current_track.as_mut() {
            if current.id == track_id {
                if current.cover_hash.is_some() || current.cover_url.is_some() {
                    return None;
                }
                current.cover_hash = Some(valid_hash);
                current.cover_ext = Some(valid_ext);
                return Some(current.clone());
            }
        }

        for queued in &mut self.state.queue {
            if queued.id == track_id {
                if queued.cover_hash.is_some() || queued.cover_url.is_some() {
                    return None;
                }
                queued.cover_hash = Some(valid_hash);
                queued.cover_ext = Some(valid_ext);
                return Some(queued.clone());
            }
        }

        None
    }

    /// Enregistre la confirmation `ReadyForTrack` d'un pair pour le morceau actif.
    pub fn mark_peer_ready(&mut self, peer_id: &PeerId, track_id: TrackId) -> bool {
        let Some(current) = &self.state.playback.current_track else {
            return false;
        };
        if current.id != track_id || !self.state.peers.contains_key(peer_id) {
            return false;
        }
        self.state.playback.ready_peers.insert(peer_id.clone());
        self.state.playback.downloads.remove(peer_id);
        true
    }

    /// Un membre s'est dit prêt alors qu'il reçoit encore le morceau actif.
    pub fn note_ready_while_receiving(&mut self, track_id: TrackId) {
        let playback = &mut self.state.playback;
        if playback.current_track.as_ref().is_some_and(|t| t.id == track_id) {
            playback.ready_while_receiving = true;
        }
    }

    /// Note l'avancement d'un membre qui reçoit le morceau actif. Retourne `true` s'il a changé.
    pub fn note_download(
        &mut self,
        peer_id: &PeerId,
        track_id: TrackId,
        progress: DownloadProgress,
    ) -> bool {
        let playback = &mut self.state.playback;
        let is_current = playback.current_track.as_ref().is_some_and(|t| t.id == track_id);
        if !is_current
            || !self.state.peers.contains_key(peer_id)
            || playback.ready_peers.contains(peer_id)
        {
            return false;
        }
        playback.downloads.insert(peer_id.clone(), progress) != Some(progress)
    }

    /// Passe le morceau actif en lecture planifiée.
    pub fn start_playback(&mut self, track_id: TrackId, host_start_at_ms: u64, position_ms: u64) -> bool {
        let Some(current) = &self.state.playback.current_track else {
            return false;
        };
        if current.id != track_id {
            return false;
        }
        self.state.playback.status = PlaybackStatus::Playing;
        self.state.playback.host_start_at_ms = Some(host_start_at_ms);
        self.state.playback.position_ms = position_ms;
        true
    }

    fn has_pausable_track(&self) -> bool {
        let current = self.state.playback.current_track.as_ref();
        current.is_some_and(|track| track.live.is_none())
    }

    /// Met la lecture en pause pour tout le salon. Un direct ne se met pas en pause.
    pub fn pause(&mut self, position_ms: u64) -> bool {
        if !self.has_pausable_track() {
            return false;
        }
        self.state.playback.status = PlaybackStatus::Paused;
        self.state.playback.position_ms = position_ms;
        self.state.playback.host_start_at_ms = None;
        true
    }

    /// Reprend la lecture pour tout le salon.
    pub fn resume(&mut self, position_ms: u64, host_start_at_ms: u64) -> bool {
        if !self.has_pausable_track() {
            return false;
        }
        self.state.playback.status = PlaybackStatus::Playing;
        self.state.playback.position_ms = position_ms;
        self.state.playback.host_start_at_ms = Some(host_start_at_ms);
        true
    }

    /// Termine le morceau en cours et avance au suivant dans la queue.
    pub fn advance_track(&mut self) -> Option<Track> {
        let next = self.state.queue.pop_front();
        match next {
            Some(track) => {
                self.activate_track(track.clone());
                Some(track)
            }
            None => {
                self.reset_playback_to_idle();
                None
            }
        }
    }

    /// Traite une demande `!skip` strictement liée au `track_id` ciblé.
    pub fn request_skip(&mut self, requester_id: &PeerId, track_id: TrackId) -> SkipOutcome {
        let Some(current) = self.state.playback.current_track.clone() else {
            return SkipOutcome::NoActiveTrack;
        };

        if current.id != track_id {
            return SkipOutcome::StaleTrack {
                expected: current.id,
                received: track_id,
            };
        }

        if !self.state.peers.contains_key(requester_id) {
            return SkipOutcome::UnknownPeer;
        }

        if current.added_by == *requester_id {
            let next_track = self.advance_track();
            return SkipOutcome::OwnerSkip {
                skipped_track: current,
                next_track,
            };
        }

        if self.state.skip_vote_track_id != Some(current.id) {
            self.state.skip_vote_track_id = Some(current.id);
            self.state.skip_votes.clear();
        }

        let required = self.state.skip_quorum();
        if !self.state.skip_votes.insert(requester_id.clone()) {
            return SkipOutcome::AlreadyVoted {
                votes: self.state.skip_votes.len(),
                required,
            };
        }

        let votes = self.state.skip_votes.len();
        if votes >= required {
            let next_track = self.advance_track();
            SkipOutcome::VotePassed {
                votes,
                required,
                skipped_track: current,
                next_track,
            }
        } else {
            SkipOutcome::VoteRecorded {
                track_id: current.id,
                votes,
                required,
            }
        }
    }

    /// Retire un pair déconnecté de `peers`, `skip_votes` et `ready_peers`.
    /// Si l'hôte se déconnecte, élit automatiquement le pair restant ayant le plus petit `PeerId`
    /// (ordre lexicographique déterministe dans le `BTreeMap`) comme nouvel hôte (*Host Failover*),
    /// puis revérifie immédiatement si le nouveau quorum déclenche un skip.
    pub fn handle_peer_disconnect(&mut self, peer_id: &PeerId) -> DisconnectOutcome {
        let Some(peer) = self.state.peers.remove(peer_id) else {
            return DisconnectOutcome::UnknownPeer;
        };

        self.state.skip_votes.remove(peer_id);
        self.state.playback.ready_peers.remove(peer_id);
        self.state.playback.downloads.remove(peer_id);
        self.arrange_queue();

        // Migration d'hôte déterministe si l'hôte vient de quitter
        let mut new_host: Option<PeerInfo> = None;
        if peer.is_host || self.state.host_id == *peer_id {
            if let Some(next_host_id) = self.state.peers.keys().next().cloned() {
                if let Some(host_peer) = self.state.peers.get_mut(&next_host_id) {
                    host_peer.is_host = true;
                    new_host = Some(host_peer.clone());
                }
                self.state.host_id = next_host_id.clone();
                self.state.is_host = self.state.local_peer_id == next_host_id;
            } else {
                self.state.host_id.clear();
                self.state.is_host = false;
            }
        }

        let required = self.state.skip_quorum();
        let votes = self.state.skip_votes.len();

        if let Some(current) = self.state.playback.current_track.clone() {
            let votes_match_active = self.state.skip_vote_track_id == Some(current.id);
            if votes_match_active && !self.state.peers.is_empty() && votes > 0 && votes >= required {
                let next_track = self.advance_track();
                return DisconnectOutcome::PeerRemovedAndSkipped {
                    peer,
                    votes,
                    required,
                    skipped_track: current,
                    next_track,
                    new_host,
                };
            }
        }

        DisconnectOutcome::PeerRemoved {
            peer,
            remaining_votes: votes,
            required_votes: required,
            new_host,
        }
    }

    fn activate_track(&mut self, track: Track) {
        let track_id = track.id;
        self.state.playback = PlaybackState {
            status: PlaybackStatus::Buffering,
            current_track: Some(track),
            position_ms: 0,
            host_start_at_ms: None,
            ready_peers: HashSet::new(),
            downloads: BTreeMap::new(),
            ready_while_receiving: false,
            starts_in_ms: 0,
        };
        self.state.skip_vote_track_id = Some(track_id);
        self.state.skip_votes.clear();
    }

    fn reset_playback_to_idle(&mut self) {
        self.state.playback = PlaybackState::default();
        self.state.skip_vote_track_id = None;
        self.state.skip_votes.clear();
    }
}

#[cfg(test)]
#[path = "room_tests.rs"]
mod tests;
