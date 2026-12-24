//! Frontière Tauri — Commandes `#[tauri::command]` et émission d'événements backend -> frontend.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use iroh::SecretKey;
use iroh_gossip::TopicId;
use serde::{Deserialize, Serialize};
use tauri::{path::BaseDirectory, AppHandle, Emitter, Manager, State};
use uuid::Uuid;

use crate::audio::{
    compute_normalization_gain, list_outputs, probe_audio_metadata, AudioDeviceInfo, AudioManager,
};
use crate::audio_input::{list_inputs, InputChoice};
use crate::audio_decode::verify_audio_content;
use crate::cover_art::{extract_embedded_cover, read_validated_cover, store_validated_cover};
use crate::cover_lookup::{build_lookup_query, CoverLookupService};
use crate::lastfm::{open_in_browser, Lastfm, LastfmStatus};
use crate::live_runtime::{self, LiveControl};
use crate::media_keys::MediaKeysManager;
use crate::p2p::{sanitize_audio_ext, BlobTransfers, HostOptions, JoinedRoom, P2pManager, P2pStatus};
use crate::p2p_directory::{PublicDirectoryListener, spawn_public_room_announcer};
use crate::p2p_code::{HostedRoom, OWN_ROOM_ERROR, RoomInvite};
use crate::p2p_guards::{
    sanitize_cover_url_option, PlayRequestRateLimiter, MAX_CONCURRENT_YTDLP_DOWNLOADS,
};
use crate::p2p_runtime::{
    self, broadcast_gossip, host_advance_from, host_confirm_skip, host_maybe_launch_track, host_now_ms, prefetch_next_queued_track, prepare_track_for_playback,
    owner_skip_text, schedule_local_play, spawn_gossip_loop, spawn_guest_clock_sync_loop, spawn_host_heartbeat_loop,
    spawn_host_track_end_loop, spawn_online_cover_lookup, sync_local_playback,
};
use crate::p2p_sync::{displayed_position_ms, PublicRoomAnnouncement, RoomTicket};
use crate::room::{
    hash_room_password, GossipMessage, PeerInfo, PlaybackStatus, QueueEdit, QueueMode, RoomManager, RoomState,
    SkipOutcome, Track, TrackSource, MAX_LIVE_DELAY_SECS,
};
use crate::scrobbler::{emit_status, send_waiting};
use crate::song_names::{shown_name, Song};
use crate::storage::{
    enforce_lru_cache_limit, now_unix_secs, FavoriteTrack, SavedChannel, StorageManager,
    UserSettings, COVER_CACHE_MAX_BYTES,
};
use crate::track_budget::{take_tracks_over_budget, StoredTrack, ROOM_TRACKS_MAX_BYTES};
use crate::track_downloads::TrackDownload;
use crate::track_export::{save_track_file, save_track_list, ListFormat};
use crate::ytdlp::{classify_query, MediaResolver, YtDlpStatus};

pub const EVENT_ROOM_STATE: &str = "room:state-updated";
pub const EVENT_ROOM_TICKET: &str = "room:ticket-updated";
pub const EVENT_P2P_STATUS: &str = "p2p:status-updated";
pub const EVENT_CHAT_MESSAGE: &str = "chat:message";
pub const EVENT_COVER_READY: &str = "track:cover-ready";

/// Suivi du morceau en préparation ou chargé dans le moteur audio local.
#[derive(Debug, Default)]
pub struct PlaybackTracker {
    /// Morceau en cours de préparation ou déjà prêt.
    preparing: Option<Uuid>,
    /// Morceau effectivement chargé dans `AudioManager`.
    loaded: Option<Uuid>,
}

impl PlaybackTracker {
    /// Démarre la préparation de `id`. Retourne `false` si elle est déjà en cours ou terminée.
    pub fn begin(&mut self, id: Uuid) -> bool {
        if self.preparing == Some(id) {
            return false;
        }
        self.preparing = Some(id);
        self.loaded = None;
        true
    }

    pub fn is_wanted(&self, id: Uuid) -> bool {
        self.preparing == Some(id)
    }

    pub fn mark_loaded(&mut self, id: Uuid) {
        if self.is_wanted(id) {
            self.loaded = Some(id);
        }
    }

    pub fn is_loaded(&self, id: Uuid) -> bool {
        self.loaded == Some(id)
    }

    /// Le son de `id` manque : il reste voulu, mais ne doit plus être lancé pour l'instant.
    pub fn mark_waiting(&mut self, id: Uuid) {
        if self.is_loaded(id) {
            self.loaded = None;
        }
    }

    /// Abandonne `id` (échec) pour qu'une prochaine synchronisation puisse réessayer.
    pub fn abandon(&mut self, id: Uuid) {
        if self.is_wanted(id) {
            *self = Self::default();
        }
    }
}

/// Attente maximale de la sortie du salon avant de fermer l'application.
const LEAVE_BEFORE_EXIT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// État applicatif partagé injecté dans Tauri (`tauri::State`).
pub struct AppState {
    pub room: tokio::sync::Mutex<RoomManager>,
    pub p2p: tokio::sync::Mutex<P2pManager>,
    pub directory: tokio::sync::Mutex<PublicDirectoryListener>,
    pub audio: tokio::sync::Mutex<AudioManager>,
    pub audio_volume: Arc<AtomicU32>,
    pub playback: std::sync::Mutex<PlaybackTracker>,
    /// Incrémenté à chaque pause, arrêt ou nouveau départ : périme les départs planifiés.
    pub play_epoch: AtomicU64,
    pub media: MediaResolver,
    pub media_keys: MediaKeysManager,
    pub storage: StorageManager,
    pub ticket: tokio::sync::Mutex<Option<String>>,
    /// Associe chaque `TrackId` à son chemin local sur disque (local, cache yt-dlp ou blob Iroh).
    pub track_files: tokio::sync::Mutex<HashMap<Uuid, PathBuf>>,
    /// Morceaux en cours de réception.
    downloads: std::sync::Mutex<HashMap<Uuid, TrackDownload>>,
    /// Morceaux du salon présents sur le disque, du plus ancien au plus récent.
    stored_tracks: tokio::sync::Mutex<Vec<StoredTrack>>,
    /// Associe chaque `TrackId` à sa pochette validée dans le cache confiné.
    pub track_covers: tokio::sync::Mutex<HashMap<Uuid, PathBuf>>,
    /// Suivi des téléchargements de pochettes en cours pour éviter les doublons.
    pub in_flight_covers: tokio::sync::Mutex<HashSet<Uuid>>,
    /// Limiteur de débit par pair pour les `PlayRequest` reçus par l'hôte.
    pub play_request_limiter: tokio::sync::Mutex<PlayRequestRateLimiter>,
    /// Borne le nombre de téléchargements `yt-dlp` simultanés côté hôte.
    pub ytdlp_semaphore: Arc<tokio::sync::Semaphore>,
    /// Service de recherche en ligne asynchrone des pochettes manquantes.
    pub cover_lookup: CoverLookupService,
    pub lastfm: Lastfm,
    pub live: LiveControl,
    /// Un seul enregistrement à la fois : deux copies du même morceau se gêneraient.
    save_lock: tokio::sync::Mutex<()>,
}

impl AppState {
    pub fn new(
        storage: StorageManager,
        media: MediaResolver,
        media_keys: MediaKeysManager,
    ) -> Self {
        let mut audio = AudioManager::default();
        let settings = storage.load_settings();
        audio.set_volume(f32::from(settings.volume_percent) / 100.0);
        if let Some(device) = settings.output_device {
            audio.select_device(device);
        }
        Self {
            room: tokio::sync::Mutex::default(),
            p2p: tokio::sync::Mutex::default(),
            directory: tokio::sync::Mutex::default(),
            audio_volume: audio.volume_handle(),
            audio: tokio::sync::Mutex::new(audio),
            playback: std::sync::Mutex::default(),
            play_epoch: AtomicU64::new(0),
            media,
            media_keys,
            lastfm: Lastfm::new(storage.clone()),
            storage,
            ticket: tokio::sync::Mutex::default(),
            track_files: tokio::sync::Mutex::default(),
            downloads: std::sync::Mutex::default(),
            stored_tracks: tokio::sync::Mutex::default(),
            track_covers: tokio::sync::Mutex::default(),
            in_flight_covers: tokio::sync::Mutex::default(),
            play_request_limiter: tokio::sync::Mutex::default(),
            ytdlp_semaphore: Arc::new(tokio::sync::Semaphore::new(
                MAX_CONCURRENT_YTDLP_DOWNLOADS,
            )),
            cover_lookup: CoverLookupService::new(),
            live: LiveControl::default(),
            save_lock: tokio::sync::Mutex::default(),
        }
    }

    /// Entrée son choisie dans les réglages.
    pub fn input_choice(&self) -> InputChoice {
        let settings = self.storage.load_settings();
        InputChoice {
            device: settings.input_device,
            channels: settings.input_channels,
        }
    }

    /// Accès au suivi de lecture (section critique courte, jamais tenue pendant un `await`).
    pub fn tracker(&self) -> std::sync::MutexGuard<'_, PlaybackTracker> {
        self.playback
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Réceptions en cours (section critique courte, jamais tenue pendant un `await`).
    pub fn downloads(&self) -> std::sync::MutexGuard<'_, HashMap<Uuid, TrackDownload>> {
        self.downloads
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Annule tout départ planifié et retourne le jeton du nouveau départ éventuel.
    pub fn next_play_epoch(&self) -> u64 {
        self.play_epoch.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub fn is_current_epoch(&self, epoch: u64) -> bool {
        self.play_epoch.load(Ordering::SeqCst) == epoch
    }

    /// Arrête le son local et oublie le morceau chargé.
    pub async fn stop_playback(&self) {
        let audio = self.audio.lock().await;
        self.next_play_epoch();
        *self.tracker() = PlaybackTracker::default();
        audio.stop();
    }

    /// Oublie les morceaux du salon et efface du disque ceux reçus ou téléchargés.
    /// Les fichiers locaux ajoutés par l'utilisateur ne sont pas touchés.
    pub async fn forget_session_tracks(&self) {
        self.live.forget();
        self.downloads().clear();
        self.track_files.lock().await.clear();
        self.stored_tracks.lock().await.clear();
        let storage = self.storage.clone();
        match tokio::task::spawn_blocking(move || storage.clear_room_tracks()).await {
            Ok(removed) => tracing::debug!("Morceaux du salon effacés : {removed}."),
            Err(err) => tracing::warn!("Effacement des morceaux du salon interrompu: {err}"),
        }
    }

    /// Vrai pour une copie gérée par l'application (reçue ou téléchargée), faux pour un
    /// fichier que l'utilisateur a ajouté depuis son propre disque.
    fn is_app_copy(&self, path: &Path) -> bool {
        let Ok(path) = path.canonicalize() else {
            return false;
        };
        [self.storage.blobs_cache_dir(), self.storage.ytdlp_cache_dir()]
            .iter()
            .filter_map(|dir| dir.canonicalize().ok())
            .any(|dir| path.starts_with(dir))
    }

    /// Enregistre l'emplacement d'un morceau du salon, puis efface les plus anciens morceaux
    /// déjà joués si la musique du salon dépasse `ROOM_TRACKS_MAX_BYTES`.
    pub async fn remember_track_file(&self, track: &Track, path: PathBuf) {
        let stored = StoredTrack {
            id: track.id,
            size_bytes: std::fs::metadata(&path).map_or(0, |meta| meta.len()),
            app_copy: self.is_app_copy(&path).then(|| path.clone()),
            blob_hash: track.blob_hash.clone(),
        };
        self.track_files.lock().await.insert(track.id, path);

        let needed: HashSet<Uuid> = {
            let room = self.room.lock().await;
            let state = room.state();
            let current = state.playback.current_track.iter();
            current.chain(&state.queue).map(|t| t.id).collect()
        };
        let dropped = {
            let mut tracks = self.stored_tracks.lock().await;
            tracks.retain(|t| t.id != stored.id);
            tracks.push(stored);
            take_tracks_over_budget(&mut tracks, &needed, ROOM_TRACKS_MAX_BYTES)
        };
        if dropped.is_empty() {
            return;
        }

        tracing::info!("Limite de place atteinte : {} morceau(x) effacé(s).", dropped.len());
        let transfers = self.transfers().await.ok();
        let mut track_files = self.track_files.lock().await;
        for old in dropped {
            if let (Some(transfers), Some(hash)) = (&transfers, &old.blob_hash) {
                transfers.release(hash);
            }
            if let Some(copy) = old.app_copy {
                track_files.remove(&old.id);
                let _ = std::fs::remove_file(copy);
            }
        }
    }

    /// Vrai si ce morceau du salon n'est pas un fichier personnel de l'utilisateur.
    pub async fn is_received_track(&self, track_id: Uuid) -> bool {
        let path = self.track_files.lock().await.get(&track_id).cloned();
        path.is_some_and(|path| self.is_app_copy(&path))
    }

    /// Fichier personnel de l'utilisateur derrière un morceau du salon, s'il en vient.
    async fn own_file(&self, track_id: Uuid) -> Option<PathBuf> {
        let path = self.track_files.lock().await.get(&track_id).cloned()?;
        (!self.is_app_copy(&path)).then_some(path)
    }

    /// Dossier d'enregistrement choisi par l'utilisateur, s'il existe encore.
    fn save_folder(&self) -> Result<PathBuf, String> {
        let folder = self
            .storage
            .load_settings()
            .save_folder
            .ok_or("Choisissez d'abord un dossier d'enregistrement dans les réglages.")?;
        if !folder.is_dir() {
            return Err(
                "Dossier d'enregistrement introuvable. Choisissez-en un autre dans les réglages."
                    .to_string(),
            );
        }
        Ok(folder)
    }

    /// Copie un morceau du salon dans le dossier d'enregistrement de l'utilisateur.
    pub async fn save_track(
        &self,
        track_id: Uuid,
        artist: String,
        title: String,
    ) -> Result<PathBuf, String> {
        let source = self.track_files.lock().await.get(&track_id).cloned();
        let source = source
            .filter(|path| path.is_file())
            .ok_or("Ce morceau n'est plus disponible : il a été effacé pour libérer de la place.")?;
        if !self.is_app_copy(&source) {
            return Err("Ce morceau vient déjà de votre ordinateur.".to_string());
        }
        let folder = self.save_folder()?;
        let _guard = self.save_lock.lock().await;
        tokio::task::spawn_blocking(move || save_track_file(&source, &folder, &artist, &title))
            .await
            .unwrap_or_else(|err| Err(anyhow::anyhow!("Copie interrompue: {err}")))
            .map_err(|err| {
                tracing::warn!("Enregistrement du morceau échoué: {err:#}");
                "Impossible d'enregistrer ce morceau.".to_string()
            })
    }

    /// Accès aux transferts de fichiers sans garder le verrou réseau.
    pub async fn transfers(&self) -> anyhow::Result<BlobTransfers> {
        self.p2p
            .lock()
            .await
            .transfers()
            .ok_or_else(|| anyhow::anyhow!("Aucune session active."))
    }

    /// Partage un fichier local ; `None` si le partage échoue.
    pub async fn share_file(&self, path: &Path) -> Option<String> {
        let transfers = self.transfers().await.ok()?;
        match transfers.share_file(path).await {
            Ok(hash) => Some(hash),
            Err(err) => {
                tracing::warn!("Partage du fichier échoué: {err:#}");
                None
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackendHealth {
    pub app_version: String,
    pub p2p_status: P2pStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatEntryKind {
    User,
    Command,
    System,
    TrackAdded,
    VoteSkip,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatEntry {
    pub id: Uuid,
    pub kind: ChatEntryKind,
    pub sender_name: String,
    pub content: String,
    pub meta: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoomSessionSnapshot {
    pub state: RoomState,
    pub ticket: Option<String>,
    pub p2p_status: P2pStatus,
}

/// Envoie l'état du salon à l'interface avec la position de lecture du moment, et le retourne.
pub async fn emit_room_state(app: &AppHandle, room: &RoomState) -> RoomState {
    let host_now = host_now_ms(&app.state::<AppState>(), room.is_host).await;
    let mut shown = room.clone();
    shown.playback.position_ms = displayed_position_ms(&room.playback, host_now);
    if let (Some(start), Some(now), Some(_)) =
        (room.playback.host_start_at_ms, host_now, room.playback.current_live())
    {
        shown.playback.starts_in_ms = start.saturating_sub(now);
    }
    let _ = app.emit(EVENT_ROOM_STATE, &shown);
    shown
}

/// Prévient que le premier lien sera plus long, le temps de télécharger `yt-dlp`.
pub fn announce_tools_download(app: &AppHandle, state: &AppState) {
    if !state.media.tools().is_ready() {
        emit_system_chat(
            app,
            ChatEntryKind::System,
            "Premier lien : téléchargement de yt-dlp (environ 40 Mo), une seule fois…".to_string(),
            None,
        );
    }
}

pub fn emit_system_chat(
    app: &AppHandle,
    kind: ChatEntryKind,
    content: String,
    meta: Option<String>,
) {
    let entry = ChatEntry {
        id: Uuid::new_v4(),
        kind,
        sender_name: "Système".to_string(),
        content,
        meta,
    };
    let _ = app.emit(EVENT_CHAT_MESSAGE, entry);
}

/// Prévient dans le chat quand la sortie audio tombe en panne, puis quand elle revient.
async fn watch_audio_output(app: &AppHandle, state: &AppState) {
    let app = app.clone();
    state.audio.lock().await.on_output_change(move |ok| {
        let text = if ok {
            "Sortie audio rétablie."
        } else {
            "Aucun son : la sortie audio ne répond pas. Vérifiez les réglages de son de l'ordinateur, l'application réessaie toute seule."
        };
        emit_system_chat(&app, ChatEntryKind::System, text.to_string(), None);
    });
}

async fn local_peer_identity(state: &AppState) -> (String, String, bool) {
    let room = state.room.lock().await;
    let rs = room.state();
    let id = rs.local_peer_id.clone();
    let name = rs
        .peers
        .get(&id)
        .map(|p| p.name.clone())
        .unwrap_or_else(|| "Vous".to_string());
    (id, name, rs.is_host)
}

/// Instant futur exprimé sur l'horloge de l'hôte, y compris quand c'est un invité qui commande.
async fn host_scheduled_now_plus(state: &AppState, is_host: bool, margin_ms: u64) -> u64 {
    host_now_ms(state, is_host)
        .await
        .unwrap_or(0)
        .saturating_add(margin_ms)
}

/// `file_path` : absent pour un live.
async fn enqueue_and_broadcast_track(
    track: Track,
    file_path: Option<PathBuf>,
    app: &AppHandle,
    state: &AppState,
) -> Result<(), String> {
    let badge = track.badge_label();
    let summary = format!("{} — {}", track.title, track.artist);
    let added_by = track.added_by_name.clone();

    let (became_active, is_host, snapshot) = {
        let mut room = state.room.lock().await;
        let active = room
            .enqueue_track(track.clone())
            .map_err(|msg| msg.to_string())?;
        (active, room.state().is_host, room.state().clone())
    };

    if let Some(file_path) = file_path {
        state.remember_track_file(&track, file_path).await;
    }

    emit_room_state(&app, &snapshot).await;
    emit_system_chat(
        app,
        ChatEntryKind::TrackAdded,
        format!("Ajouté : {summary}"),
        Some(format!("{badge} · par {added_by}")),
    );

    broadcast_gossip(state, &GossipMessage::TrackAdded { track: track.clone() }).await;
    if is_host {
        broadcast_gossip(state, &GossipMessage::StateSync { state: snapshot }).await;
    }

    if became_active {
        prepare_track_for_playback(app.clone(), track);
    } else {
        prefetch_next_queued_track(app.clone());
    }
    Ok(())
}

#[tauri::command]
pub async fn get_backend_health(state: State<'_, AppState>) -> Result<BackendHealth, String> {
    let p2p_status = state.p2p.lock().await.status();
    Ok(BackendHealth {
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        p2p_status,
    })
}

#[tauri::command]
pub async fn get_ytdlp_status(state: State<'_, AppState>) -> Result<YtDlpStatus, String> {
    Ok(state.media.check_availability().await)
}

/// Sorties son. Les lister peut prendre un instant, sans jamais bloquer la lecture.
#[tauri::command]
pub async fn list_audio_devices() -> Result<Vec<AudioDeviceInfo>, String> {
    Ok(tokio::task::spawn_blocking(list_outputs).await.unwrap_or_default())
}

/// Entrées son. Les lister peut prendre un instant, sans jamais bloquer la lecture.
#[tauri::command]
pub async fn list_input_devices() -> Result<Vec<AudioDeviceInfo>, String> {
    Ok(tokio::task::spawn_blocking(list_inputs).await.unwrap_or_default())
}

/// Mesure le niveau de l'entrée choisie, tant que l'interface le lit.
#[tauri::command]
pub async fn start_input_test(app: AppHandle) -> Result<(), String> {
    live_runtime::start_input_test(&app).await
}

#[tauri::command]
pub async fn stop_input_test(state: State<'_, AppState>) -> Result<(), String> {
    state.live.stop_test();
    Ok(())
}

/// Niveau de l'entrée depuis la lecture précédente, de 0 à 1.
#[tauri::command]
pub async fn get_input_level(state: State<'_, AppState>) -> Result<f32, String> {
    Ok(state.live.take_level())
}

#[tauri::command]
pub async fn select_audio_device(
    device_id: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let mut audio = state.audio.lock().await;
    audio.select_device(device_id);
    Ok(())
}

#[tauri::command]
pub async fn set_volume(volume: f32, state: State<'_, AppState>) -> Result<f32, String> {
    let mut audio = state.audio.lock().await;
    audio.set_volume(volume);
    Ok(audio.volume())
}

/// Salon à ouvrir sur cet ordinateur.
struct RoomToHost {
    /// Identifiant du salon à rouvrir, `None` pour un nouveau salon.
    room_id: Option<TopicId>,
    name: String,
    is_public: bool,
    password_hash: Option<String>,
}

fn clean_password(password: Option<String>) -> Option<String> {
    password
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
}

async fn hash_password(password: String) -> Result<String, String> {
    tokio::task::spawn_blocking(move || hash_room_password(&password))
        .await
        .map_err(|_| "Impossible de sécuriser le mot de passe du salon.".to_string())?
}

fn load_identity(state: &AppState) -> Result<SecretKey, String> {
    state.storage.load_or_create_secret_key().map_err(|e| {
        tracing::error!("Impossible de charger l'identité locale: {e:#}");
        "Impossible d'initialiser le profil local.".to_string()
    })
}

/// Le salon précédent est déjà fermé quand une ouverture échoue : l'interface doit le refléter.
async fn show_no_room(app: &AppHandle, state: &AppState) {
    *state.room.lock().await = RoomManager::new();
    *state.ticket.lock().await = None;
    let _ = app.emit(EVENT_ROOM_STATE, RoomState::default());
    let _ = app.emit(EVENT_ROOM_TICKET, Option::<String>::None);
    let _ = app.emit(EVENT_P2P_STATUS, P2pStatus::Disconnected);
}

#[tauri::command]
pub async fn create_room(
    room_name: String,
    username: String,
    is_public: Option<bool>,
    password: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<RoomSessionSnapshot, String> {
    let trimmed_room = room_name.trim();
    let trimmed_user = username.trim();
    if trimmed_room.is_empty() || trimmed_user.is_empty() {
        return Err("Le nom du salon et le pseudo sont requis.".to_string());
    }

    let is_public = is_public.unwrap_or(false);
    let password_hash = match clean_password(password).filter(|_| !is_public) {
        Some(pw) => Some(hash_password(pw).await?),
        None => None,
    };
    let room = RoomToHost {
        room_id: None,
        name: trimmed_room.to_string(),
        is_public,
        password_hash,
    };
    host_room(room, trimmed_user, &app, &state).await
}

/// Rouvre un salon du carnet : en tant qu'hôte s'il est hébergé ici, sinon en le rejoignant.
/// Un salon hébergé garde son nom, son ticket et son mot de passe, mais repart sans morceaux.
#[tauri::command]
pub async fn reopen_room(
    channel_id: String,
    username: String,
    password: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<RoomSessionSnapshot, String> {
    let trimmed_user = username.trim();
    if trimmed_user.is_empty() {
        return Err("Le nom du salon et le pseudo sont requis.".to_string());
    }
    let channel = state
        .storage
        .load_channels()
        .into_iter()
        .find(|c| c.id == channel_id)
        .ok_or("Ce salon n'est plus dans votre carnet.")?;

    if !channel.is_hosted_by(Some(load_identity(&state)?.public())) {
        // Le ticket complet évite de repasser par l'annuaire.
        return enter_room(
            &channel.ticket,
            channel.code,
            trimmed_user,
            password,
            &app,
            &state,
        )
        .await;
    }

    let ticket = RoomTicket::decode(&channel.ticket).map_err(|e| format!("{e:#}"))?;
    let password_hash = match (&channel.password_hash, clean_password(password)) {
        (Some(hash), _) => Some(hash.clone()),
        // Mot de passe non retenu par une ancienne version : ne jamais rouvrir sans protection.
        (None, None) if channel.needs_password() => {
            return Err("Ce salon est protégé par un mot de passe.".to_string());
        }
        (None, Some(pw)) if !channel.is_public => Some(hash_password(pw).await?),
        (None, _) => None,
    };
    let room = RoomToHost {
        room_id: Some(ticket.topic_id()),
        name: channel.name,
        is_public: channel.is_public,
        password_hash,
    };
    host_room(room, trimmed_user, &app, &state).await
}

async fn host_room(
    room: RoomToHost,
    username: &str,
    app: &AppHandle,
    state: &AppState,
) -> Result<RoomSessionSnapshot, String> {
    let RoomToHost {
        room_id,
        name,
        is_public,
        password_hash,
    } = room;
    let requires_password = password_hash.is_some();

    state.stop_playback().await;
    state.forget_session_tracks().await;
    watch_audio_output(app, state).await;
    state.track_covers.lock().await.clear();
    state.in_flight_covers.lock().await.clear();
    state.play_request_limiter.lock().await.clear();

    let settings = state.storage.load_settings();
    let secret_key = load_identity(state)?;
    let sessions_dir = state.storage.blobs_sessions_dir();

    // État remis à chaque invité admis, lu au moment de son entrée.
    let snapshot_app = app.clone();
    let options = HostOptions {
        room_id,
        room_name: name.clone(),
        is_public,
        password_hash: password_hash.clone(),
        snapshot: Arc::new(move || {
            let app = snapshot_app.clone();
            Box::pin(async move { app.state::<AppState>().room.lock().await.state().clone() })
        }),
    };
    // Un ancien salon ne doit pas être présenté pendant l'ouverture du nouveau.
    *state.room.lock().await = RoomManager::new();

    let hosted = state
        .p2p
        .lock()
        .await
        .start_host(
            secret_key,
            settings.privacy_relay_only,
            options,
            &sessions_dir,
        )
        .await;
    let HostedRoom {
        host_id,
        room_id,
        code,
        ticket: full_ticket,
        receiver: gossip_rx,
    } = match hosted {
        Ok(hosted) => hosted,
        Err(err) => {
            show_no_room(app, state).await;
            return Err(format!("{err:#}"));
        }
    };

    let ticket = code.to_string();
    let _ = state.storage.upsert_channel(SavedChannel {
        id: room_id.to_string(),
        name: name.clone(),
        topic_id: room_id.to_string(),
        ticket: full_ticket,
        code: Some(ticket.clone()),
        is_host: true,
        is_public,
        last_joined_at: now_unix_secs(),
        saved_queue: Vec::new(),
        password_hash,
    });

    let manager = RoomManager::create_room_with_options(
        name.clone(),
        host_id.to_string(),
        username.to_string(),
        is_public,
        requires_password,
    );
    let snapshot_state = manager.state().clone();
    *state.room.lock().await = manager;
    *state.ticket.lock().await = Some(ticket.clone());

    let gossip_task = spawn_gossip_loop(app.clone(), gossip_rx);
    let hb_task = spawn_host_heartbeat_loop(app.clone());
    {
        let mut p2p = state.p2p.lock().await;
        p2p.register_task(gossip_task);
        p2p.register_task(hb_task);
        p2p.register_task(spawn_host_track_end_loop(app.clone()));
        if is_public {
            let ann_task = spawn_public_room_announcer(app.clone());
            p2p.register_task(ann_task);
        }
    }

    let p2p_status = state.p2p.lock().await.status();
    let snapshot_state = emit_room_state(app, &snapshot_state).await;
    let _ = app.emit(EVENT_ROOM_TICKET, Some(ticket.clone()));
    let _ = app.emit(EVENT_P2P_STATUS, p2p_status);
    let visibility = if is_public {
        "Public"
    } else if requires_password {
        "Privé (protégé par mot de passe)"
    } else {
        "Privé"
    };
    emit_system_chat(
        app,
        ChatEntryKind::System,
        format!("Salon « {name} » ouvert — {visibility}."),
        Some("Copiez le ticket en haut à gauche pour inviter vos amis.".to_string()),
    );

    Ok(RoomSessionSnapshot {
        state: snapshot_state,
        ticket: Some(ticket),
        p2p_status,
    })
}

#[tauri::command]
pub async fn join_room(
    ticket: String,
    username: String,
    password: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<RoomSessionSnapshot, String> {
    let trimmed_ticket = ticket.trim();
    let trimmed_user = username.trim();
    if trimmed_ticket.is_empty() || trimmed_user.is_empty() {
        return Err("Le ticket de salon et le pseudo sont requis.".to_string());
    }
    enter_room(trimmed_ticket, None, trimmed_user, password, &app, &state).await
}

/// `code` : ticket court déjà connu d'un salon du carnet, rejoint avec son ticket complet.
async fn enter_room(
    ticket: &str,
    code: Option<String>,
    username: &str,
    password: Option<String>,
    app: &AppHandle,
    state: &AppState,
) -> Result<RoomSessionSnapshot, String> {
    let secret_key = load_identity(state)?;
    // Vérifié avant de quitter le salon en cours.
    let invite = RoomInvite::parse(ticket).map_err(|e| format!("{e:#}"))?;
    let (code, own_room) = match &invite {
        RoomInvite::Code(typed) => {
            let typed = typed.to_string();
            let own = state.storage.load_channels().iter().any(|c| {
                c.code.as_ref() == Some(&typed) && c.is_hosted_by(Some(secret_key.public()))
            });
            (Some(typed), own)
        }
        RoomInvite::Ticket(t) => (
            code,
            t.host_endpoint_id().ok() == Some(secret_key.public()),
        ),
    };
    if own_room {
        return Err(OWN_ROOM_ERROR.to_string());
    }

    state.stop_playback().await;
    state.forget_session_tracks().await;
    watch_audio_output(app, state).await;
    state.track_covers.lock().await.clear();
    state.in_flight_covers.lock().await.clear();
    state.play_request_limiter.lock().await.clear();

    let settings = state.storage.load_settings();
    let sessions_dir = state.storage.blobs_sessions_dir();

    let joined = state
        .p2p
        .lock()
        .await
        .join_with_invite(
            invite,
            secret_key,
            settings.privacy_relay_only,
            clean_password(password),
            &sessions_dir,
        )
        .await;
    let JoinedRoom {
        local_id,
        ticket: parsed_ticket,
        state: remote_state,
        receiver: gossip_rx,
    } = match joined {
        Ok(joined) => joined,
        Err(err) => {
            show_no_room(app, state).await;
            return Err(format!("{err:#}"));
        }
    };

    let topic_hex = parsed_ticket.topic_id().to_string();

    let full_ticket = parsed_ticket.encode().map_err(|e| format!("{e:#}"))?;
    let shared_ticket = code.clone().unwrap_or_else(|| full_ticket.clone());
    let _ = state.storage.upsert_channel(SavedChannel {
        id: topic_hex,
        name: parsed_ticket.room_name.clone(),
        topic_id: parsed_ticket.topic_id().to_string(),
        ticket: full_ticket,
        code,
        is_host: false,
        is_public: parsed_ticket.is_public,
        last_joined_at: now_unix_secs(),
        saved_queue: Vec::new(),
        password_hash: None,
    });

    let mut manager = RoomManager::join_room(local_id.to_string());
    let local_peer = PeerInfo {
        id: local_id.to_string(),
        name: username.to_string(),
        is_host: false,
    };
    manager.upsert_peer(local_peer);
    manager.apply_state_sync(remote_state);

    let snapshot_state = manager.state().clone();
    *state.room.lock().await = manager;
    *state.ticket.lock().await = Some(shared_ticket.clone());

    let gossip_task = spawn_gossip_loop(app.clone(), gossip_rx);
    let clock_task = spawn_guest_clock_sync_loop(app.clone());
    {
        let mut p2p = state.p2p.lock().await;
        p2p.register_task(gossip_task);
        p2p.register_task(clock_task);
    }

    // La présentation aux autres membres part de la boucle Gossip, une fois réellement connecté.
    sync_local_playback(app).await;

    let p2p_status = state.p2p.lock().await.status();
    let snapshot_state = emit_room_state(app, &snapshot_state).await;
    let _ = app.emit(EVENT_ROOM_TICKET, Some(shared_ticket.clone()));
    let _ = app.emit(EVENT_P2P_STATUS, p2p_status);
    emit_system_chat(
        app,
        ChatEntryKind::System,
        format!("Connexion au salon « {} »…", parsed_ticket.room_name),
        None,
    );

    Ok(RoomSessionSnapshot {
        state: snapshot_state,
        ticket: Some(shared_ticket),
        p2p_status,
    })
}

#[tauri::command]
pub async fn leave_room(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let local_id = state.room.lock().await.state().local_peer_id.clone();
    if !local_id.is_empty() {
        broadcast_gossip(&state, &GossipMessage::PeerGoodbye { peer_id: local_id }).await;
    }

    state.stop_playback().await;
    state.media_keys.sync_state(None, PlaybackStatus::Idle, 0);
    state.p2p.lock().await.shutdown().await;
    *state.room.lock().await = RoomManager::new();
    *state.ticket.lock().await = None;
    state.forget_session_tracks().await;
    state.track_covers.lock().await.clear();
    state.in_flight_covers.lock().await.clear();
    state.play_request_limiter.lock().await.clear();

    let _ = app.emit(EVENT_ROOM_STATE, RoomState::default());
    let _ = app.emit(EVENT_ROOM_TICKET, Option::<String>::None);
    let _ = app.emit(EVENT_P2P_STATUS, P2pStatus::Disconnected);
    Ok(())
}

#[tauri::command]
pub async fn send_chat_message(
    content: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return Ok(());
    }

    let (sender_id, sender_name, _) = local_peer_identity(&state).await;
    let id = Uuid::new_v4();
    let is_command = trimmed.starts_with('!') || trimmed.starts_with("m!");
    let entry = ChatEntry {
        id,
        kind: if is_command {
            ChatEntryKind::Command
        } else {
            ChatEntryKind::User
        },
        sender_name: sender_name.clone(),
        content: trimmed.to_string(),
        meta: None,
    };
    let _ = app.emit(EVENT_CHAT_MESSAGE, entry);

    broadcast_gossip(
        &state,
        &GossipMessage::Chat {
            id,
            sender_id,
            sender_name,
            content: trimmed.to_string(),
        },
    )
    .await;
    Ok(())
}

#[tauri::command]
pub async fn request_play(
    query: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let trimmed = query.trim().to_string();
    if trimmed.is_empty() {
        return Err("Indiquez une URL ou un titre à rechercher.".to_string());
    }
    classify_query(&trimmed).map_err(|msg| msg.to_string())?;

    let (requester_id, requester_name, is_host) = local_peer_identity(&state).await;

    // Distribution unifiée : un invité délègue le téléchargement yt-dlp à l'hôte
    if !is_host {
        emit_system_chat(
            &app,
            ChatEntryKind::System,
            format!("Demande envoyée à l'hôte : {trimmed}…"),
            None,
        );
        broadcast_gossip(
            &state,
            &GossipMessage::PlayRequest {
                requester_id,
                requester_name,
                query: trimmed,
            },
        )
        .await;
        return Ok(());
    }

    if state.room.lock().await.is_queue_full() {
        return Err("La queue est pleine.".to_string());
    }

    let _download_permit = Arc::clone(&state.ytdlp_semaphore)
        .try_acquire_owned()
        .map_err(|_| "Patiente un instant avant d'ajouter un autre titre.".to_string())?;

    emit_system_chat(
        &app,
        ChatEntryKind::System,
        format!("Résolution média (hôte) : {trimmed}…"),
        None,
    );

    announce_tools_download(&app, &state);
    let resolved = state
        .media
        .resolve_and_download(&trimmed)
        .await
        .map_err(|e| format!("{e:#}"))?;

    let blob_hash = state.share_file(&resolved.file_path).await;

    let track = Track {
        id: Uuid::new_v4(),
        title: resolved.title,
        artist: resolved.artist,
        duration_ms: resolved.duration_ms,
        source: resolved.source,
        quality: resolved.quality,
        song: resolved.song,
        source_url: resolved.source_url,
        cover_url: sanitize_cover_url_option(resolved.cover_url),
        cover_hash: None,
        cover_ext: None,
        blob_hash,
        file_ext: resolved.file_ext,
        live: None,
        added_by: requester_id,
        added_by_name: requester_name,
    };

    enqueue_and_broadcast_track(track, Some(resolved.file_path), &app, &state).await?;
    Ok(())
}

/// Applique à un fichier local le contrôle que feront les autres membres à la réception :
/// extension autorisée et contenu réellement audio.
fn verify_shareable_audio(path: &Path) -> anyhow::Result<()> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
    verify_audio_content(path, sanitize_audio_ext(ext)?)
}

#[tauri::command]
pub async fn add_local_file(
    path: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    if state.room.lock().await.is_queue_full() {
        return Err("La queue est pleine.".to_string());
    }

    let file_path = PathBuf::from(path.trim());
    if !file_path.is_file() {
        return Err("Fichier introuvable.".to_string());
    }

    let track_id = Uuid::new_v4();
    let probe_path = file_path.clone();
    let covers_dir = state.storage.covers_cache_dir();
    let (probed, stored_cover) = tokio::task::spawn_blocking(move || {
        verify_shareable_audio(&probe_path)?;
        let probed = probe_audio_metadata(&probe_path)?;
        let stored = match extract_embedded_cover(&probe_path) {
            Ok(Some(validated)) => match store_validated_cover(&covers_dir, track_id, &validated) {
                Ok(path) => {
                    let _ = enforce_lru_cache_limit(&covers_dir, COVER_CACHE_MAX_BYTES);
                    Some((path, validated.format.ext().to_string()))
                }
                Err(err) => {
                    tracing::debug!("Stockage pochette locale ignoré: {err}");
                    None
                }
            },
            Ok(None) => None,
            Err(err) => {
                tracing::debug!("Extraction pochette locale ignorée: {err}");
                None
            }
        };
        Ok::<_, anyhow::Error>((probed, stored))
    })
    .await
    .map_err(|e| {
        tracing::error!("Erreur thread probing: {e}");
        "Impossible d'analyser le fichier audio.".to_string()
    })?
    .map_err(|e| {
        tracing::warn!(
            "Analyse du fichier audio échouée ({}): {e:#}",
            file_path.display()
        );
        "Format audio non reconnu ou fichier illisible.".to_string()
    })?;

    let blob_hash = state.share_file(&file_path).await;
    let (cover_hash, cover_ext) = if let Some((cover_path, ext)) = stored_cover {
        state
            .track_covers
            .lock()
            .await
            .insert(track_id, cover_path.clone());
        let hash = state.share_file(&cover_path).await;
        let ext_opt = hash.as_ref().map(|_| ext);
        (hash, ext_opt)
    } else {
        (None, None)
    };
    let (added_by, added_by_name, _) = local_peer_identity(&state).await;

    let has_cover = cover_hash.is_some();
    let lookup_artist = probed.artist.clone();
    let lookup_title = probed.title.clone();
    let lookup_album = probed.album.clone();
    let song = probed.tagged_song();

    let track = Track {
        id: track_id,
        title: probed.title,
        artist: probed.artist,
        duration_ms: probed.duration_ms,
        source: TrackSource::LocalFile,
        quality: probed.quality,
        song,
        source_url: None,
        cover_url: None,
        cover_hash,
        cover_ext,
        blob_hash,
        file_ext: probed.file_ext,
        live: None,
        added_by,
        added_by_name,
    };

    enqueue_and_broadcast_track(track, Some(file_path.clone()), &app, &state).await?;

    if !has_cover && state.storage.load_settings().online_cover_lookup {
        if let Some(query) = build_lookup_query(
            Some(&lookup_artist),
            Some(&lookup_title),
            lookup_album.as_deref(),
            Some(&file_path),
        ) {
            let expected_topic = state.p2p.lock().await.topic_id();
            spawn_online_cover_lookup(app.clone(), track_id, query, expected_topic);
        }
    }

    Ok(())
}

/// Remet dans la file un morceau déjà joué dans ce salon, au nom de l'utilisateur.
///
/// Reprend le fichier encore présent sur cet ordinateur, même s'il vient d'un autre membre ;
/// sinon le lien d'origine.
#[tauri::command]
pub async fn replay_track(
    track: Track,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let file_path = state.track_files.lock().await.get(&track.id).cloned();
    let Some(file_path) = file_path.filter(|path| path.is_file()) else {
        let url = track.source_url.ok_or(
            "Ce morceau n'est plus disponible : il a été effacé pour libérer de la place.",
        )?;
        return request_play(url, app, state).await;
    };
    if state.room.lock().await.is_queue_full() {
        return Err("La queue est pleine.".to_string());
    }

    let (added_by, added_by_name, _) = local_peer_identity(&state).await;
    let mut replayed = Track {
        id: Uuid::new_v4(),
        blob_hash: state.share_file(&file_path).await,
        added_by,
        added_by_name,
        ..track
    };
    let cover_path = state.track_covers.lock().await.get(&track.id).cloned();
    if let Some(cover_path) = cover_path.filter(|path| path.is_file()) {
        if let Some(hash) = state.share_file(&cover_path).await {
            replayed.cover_hash = Some(hash);
            replayed.cover_ext = cover_path
                .extension()
                .map(|ext| ext.to_string_lossy().into_owned());
        }
        state.track_covers.lock().await.insert(replayed.id, cover_path);
    }
    enqueue_and_broadcast_track(replayed, Some(file_path), &app, &state).await
}

/// Remet un favori dans la file, depuis le fichier de l'utilisateur ou le lien d'origine.
#[tauri::command]
pub async fn replay_favorite(
    favorite_id: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let favorite = state
        .storage
        .load_favorites()
        .into_iter()
        .find(|fav| fav.id == favorite_id)
        .ok_or("Ce morceau n'est plus dans vos favoris.")?;
    if let Some(path) = favorite.file_path {
        if !path.is_file() {
            return Err("Ce fichier a été déplacé ou supprimé de votre ordinateur.".to_string());
        }
        return add_local_file(path.to_string_lossy().into_owned(), app, state).await;
    }
    let url = favorite.source_url.ok_or(
        "Ce favori n'a ni lien ni fichier sur votre ordinateur : ajoutez le morceau vous-même.",
    )?;
    request_play(url, app, state).await
}

/// Lit une pochette validée depuis le cache confiné pour affichage local côté frontend.
/// Retourne un buffer vide si aucune pochette locale valide n'est disponible.
#[tauri::command]
pub async fn get_track_cover(
    track_id: String,
    state: State<'_, AppState>,
) -> Result<tauri::ipc::Response, String> {
    let Ok(parsed_id) = Uuid::parse_str(track_id.trim()) else {
        return Ok(tauri::ipc::Response::new(Vec::<u8>::new()));
    };
    let Some(cover_path) = state.track_covers.lock().await.get(&parsed_id).cloned() else {
        return Ok(tauri::ipc::Response::new(Vec::<u8>::new()));
    };
    let covers_dir = state.storage.covers_cache_dir();
    let bytes = tokio::task::spawn_blocking(move || {
        read_validated_cover(&covers_dir, &cover_path)
            .map(|c| c.bytes)
            .unwrap_or_default()
    })
    .await
    .unwrap_or_default();

    Ok(tauri::ipc::Response::new(bytes))
}

/// Enregistre un morceau du salon et retourne le nom du fichier créé.
#[tauri::command]
pub async fn save_track(
    track_id: Uuid,
    artist: String,
    title: String,
    state: State<'_, AppState>,
) -> Result<String, String> {
    let path = state.save_track(track_id, artist, title).await?;
    Ok(path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned())
}

/// Enregistre la liste des morceaux joués et retourne le nom du fichier créé.
#[tauri::command]
pub async fn save_history(
    date: String,
    room: String,
    format: ListFormat,
    text: String,
    state: State<'_, AppState>,
) -> Result<String, String> {
    let folder = state.save_folder()?;
    let _guard = state.save_lock.lock().await;
    let path = tokio::task::spawn_blocking(move || {
        save_track_list(&folder, &date, &room, format, &text)
    })
        .await
        .unwrap_or_else(|err| Err(anyhow::anyhow!("Écriture interrompue: {err}")))
        .map_err(|err| {
            tracing::warn!("Enregistrement de la liste échoué: {err:#}");
            "Impossible d'enregistrer la liste.".to_string()
        })?;
    Ok(path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned())
}

#[tauri::command]
pub async fn toggle_play_pause(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let status = state.room.lock().await.state().playback.status;
    match status {
        PlaybackStatus::Playing => pause_playback(app, state).await,
        PlaybackStatus::Paused => resume_playback(app, state).await,
        // En préparation : l'hôte peut lancer sans attendre les membres qui reçoivent encore.
        PlaybackStatus::Buffering => {
            let current = state.room.lock().await.state().playback.current_track.clone();
            if let Some(track) = current {
                host_maybe_launch_track(&app, track.id, true).await;
            }
            Ok(())
        }
        PlaybackStatus::Idle => Ok(()),
    }
}

#[tauri::command]
pub async fn pause_playback(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let (requester_id, _, _) = local_peer_identity(&state).await;
    let (status, is_live) = {
        let room = state.room.lock().await;
        let playback = &room.state().playback;
        (playback.status, playback.current_live().is_some())
    };
    if status != PlaybackStatus::Playing {
        return Ok(());
    }
    if is_live {
        return Err("Un live ne se met pas en pause. Tapez !endlive pour l'arrêter.".to_string());
    }
    state.next_play_epoch();
    let current_pos = {
        let audio = state.audio.lock().await;
        audio.pause();
        audio.position_ms()
    };

    let updated = {
        let mut room = state.room.lock().await;
        room.pause(current_pos).then(|| room.state().clone())
    };
    if let Some(rs) = updated {
        emit_room_state(&app, &rs).await;
        state.media_keys.sync_state(
            rs.playback.current_track.as_ref(),
            rs.playback.status,
            current_pos,
        );
        broadcast_gossip(
            &state,
            &GossipMessage::Pause {
                requester_id,
                position_ms: current_pos,
            },
        )
        .await;
    }
    Ok(())
}

#[tauri::command]
pub async fn resume_playback(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let (requester_id, _, is_host) = local_peer_identity(&state).await;
    // Position de la pause commune : chacun repart du même point.
    let current_pos = {
        let room = state.room.lock().await;
        let playback = &room.state().playback;
        if playback.status != PlaybackStatus::Paused {
            return Ok(());
        }
        playback.position_ms
    };
    let host_start_at_ms = host_scheduled_now_plus(&state, is_host, 250).await;

    let updated = {
        let mut room = state.room.lock().await;
        room.resume(current_pos, host_start_at_ms)
            .then(|| room.state().clone())
    };
    if let Some(rs) = updated {
        emit_room_state(&app, &rs).await;
        state.media_keys.sync_state(
            rs.playback.current_track.as_ref(),
            rs.playback.status,
            current_pos,
        );
        broadcast_gossip(
            &state,
            &GossipMessage::Resume {
                requester_id,
                position_ms: current_pos,
                host_start_at_ms,
            },
        )
        .await;
        schedule_local_play(app, host_start_at_ms, Some(current_pos));
    }
    Ok(())
}

/// Met un live dans la queue, au nom de l'utilisateur.
#[tauri::command]
pub async fn request_live(
    delay_secs: u16,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    if delay_secs > MAX_LIVE_DELAY_SECS {
        return Err("Un live commence au plus tard 60 secondes après votre tour.".to_string());
    }
    let (performer_id, name, _) = local_peer_identity(&state).await;
    {
        let room = state.room.lock().await;
        let rs = room.state();
        let mut tracks = rs.playback.current_track.iter().chain(&rs.queue);
        if tracks.any(|t| t.live.is_some() && t.added_by == performer_id) {
            return Err("Vous avez déjà un live dans la queue.".to_string());
        }
    }
    let inputs = tokio::task::spawn_blocking(list_inputs).await.unwrap_or_default();
    if inputs.is_empty() {
        return Err("Aucune entrée son trouvée sur cet ordinateur.".to_string());
    }
    let track = Track::new_live(performer_id, name, delay_secs);
    // Avant l'ajout : le tour peut arriver tout de suite.
    state.live.allow(track.id);
    enqueue_and_broadcast_track(track, None, &app, &state).await
}

/// Arrête le live en cours : réservé à l'hôte et à la personne en live.
#[tauri::command]
pub async fn end_live(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let (track, is_own, is_host) = {
        let room = state.room.lock().await;
        let rs = room.state();
        let track = rs.playback.current_live().cloned().ok_or("Aucun live en cours.")?;
        let is_own = track.added_by == rs.local_peer_id;
        (track, is_own, rs.is_host)
    };
    if is_own {
        skip_track(&app, Some(track.id)).await;
    } else if is_host {
        emit_system_chat(&app, ChatEntryKind::VoteSkip, owner_skip_text(&track), None);
        host_advance_from(&app, track.id).await;
    } else {
        return Err("Seuls l'hôte et la personne en live peuvent l'arrêter.".to_string());
    }
    Ok(())
}

#[tauri::command]
pub async fn request_skip(app: AppHandle) -> Result<(), String> {
    skip_track(&app, None).await;
    Ok(())
}

/// Passe le morceau en cours, ou vote pour. Avec `only`, sans effet si ce n'est plus celui-là.
pub async fn skip_track(app: &AppHandle, only: Option<Uuid>) {
    let state = app.state::<AppState>();
    let (requester_id, track_id, outcome, updated_state) = {
        let mut room = state.room.lock().await;
        let local_id = room.state().local_peer_id.clone();
        let current = room.state().playback.current_track.as_ref().map(|t| t.id);
        let Some(track_id) = current.filter(|id| only.is_none_or(|only| only == *id)) else {
            return;
        };
        let outcome = room.request_skip(&local_id, track_id);
        (local_id, track_id, outcome, room.state().clone())
    };

    emit_room_state(app, &updated_state).await;
    broadcast_gossip(
        &state,
        &GossipMessage::VoteSkip {
            requester_id,
            track_id,
        },
    )
    .await;
    host_confirm_skip(&state, &outcome).await;

    match outcome {
        SkipOutcome::OwnerSkip {
            skipped_track,
            next_track,
        } => {
            emit_system_chat(
                app,
                ChatEntryKind::VoteSkip,
                owner_skip_text(&skipped_track),
                None,
            );
            if let Some(next) = next_track {
                prepare_track_for_playback(app.clone(), next);
            } else {
                state.stop_playback().await;
            }
        }
        SkipOutcome::VoteRecorded {
            votes, required, ..
        } => {
            emit_system_chat(
                app,
                ChatEntryKind::VoteSkip,
                format!("Vote pour passer : {votes}/{required}"),
                None,
            );
        }
        SkipOutcome::VotePassed {
            votes,
            required,
            skipped_track,
            next_track,
        } => {
            emit_system_chat(
                app,
                ChatEntryKind::VoteSkip,
                format!(
                    "Vote adopté ({votes}/{required}) — {} passé.",
                    skipped_track.title
                ),
                None,
            );
            if let Some(next) = next_track {
                prepare_track_for_playback(app.clone(), next);
            } else {
                state.stop_playback().await;
            }
        }
        SkipOutcome::AlreadyVoted { votes, required } => {
            emit_system_chat(
                app,
                ChatEntryKind::System,
                format!("Vous avez déjà voté pour passer ({votes}/{required})."),
                None,
            );
        }
        SkipOutcome::NoActiveTrack | SkipOutcome::UnknownPeer | SkipOutcome::StaleTrack { .. } => {}
    }
}

#[tauri::command]
pub async fn set_queue_mode(mode: QueueMode, app: AppHandle) -> Result<(), String> {
    p2p_runtime::set_queue_mode(&app, mode).await;
    Ok(())
}

#[tauri::command]
pub async fn edit_queue(edit: QueueEdit, app: AppHandle) -> Result<(), String> {
    p2p_runtime::edit_queue(&app, edit).await;
    Ok(())
}

#[tauri::command]
pub async fn seek_track(
    position_ms: u64,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let (requester_id, _, is_host) = local_peer_identity(&state).await;
    let host_start_at_ms = host_scheduled_now_plus(&state, is_host, 250).await;

    let (was_playing, updated) = {
        let mut room = state.room.lock().await;
        // Un direct n'a pas de position. En préparation, un saut mettrait le salon en pause avant le départ commun.
        if matches!(
            room.state().playback.status,
            PlaybackStatus::Playing | PlaybackStatus::Paused
        ) && room.state().playback.current_live().is_none()
        {
            let is_playing = room.state().playback.status == PlaybackStatus::Playing;
            if is_playing {
                room.resume(position_ms, host_start_at_ms);
            } else {
                room.pause(position_ms);
            }
            (is_playing, Some(room.state().clone()))
        } else {
            (false, None)
        }
    };

    if let Some(rs) = updated {
        emit_room_state(&app, &rs).await;
        if was_playing {
            broadcast_gossip(
                &state,
                &GossipMessage::Seek {
                    requester_id,
                    position_ms,
                    host_start_at_ms,
                },
            )
            .await;
            schedule_local_play(app, host_start_at_ms, Some(position_ms));
        } else {
            state.audio.lock().await.seek(position_ms);
            broadcast_gossip(
                &state,
                &GossipMessage::Pause {
                    requester_id,
                    position_ms,
                },
            )
            .await;
        }
    }
    Ok(())
}

/// Salon du carnet tel que l'interface le voit, sans l'empreinte du mot de passe.
#[derive(Debug, Clone, Serialize)]
pub struct SavedChannelView {
    id: String,
    name: String,
    ticket: String,
    is_host: bool,
    is_public: bool,
    /// Le mot de passe doit être saisi avant de rouvrir ou de rejoindre le salon.
    needs_password: bool,
}

fn view_channels(state: &AppState, channels: Vec<SavedChannel>) -> Vec<SavedChannelView> {
    let local_id = load_identity(state).ok().map(|key| key.public());
    channels
        .into_iter()
        .map(|channel| SavedChannelView {
            is_host: channel.is_hosted_by(local_id),
            needs_password: channel.needs_password(),
            ticket: channel.shared_ticket().to_string(),
            id: channel.id,
            name: channel.name,
            is_public: channel.is_public,
        })
        .collect()
}

#[tauri::command]
pub async fn get_saved_channels(
    state: State<'_, AppState>,
) -> Result<Vec<SavedChannelView>, String> {
    Ok(view_channels(&state, state.storage.load_channels()))
}

#[tauri::command]
pub async fn delete_saved_channel(
    channel_id: String,
    state: State<'_, AppState>,
) -> Result<Vec<SavedChannelView>, String> {
    let channels = state.storage.delete_channel(&channel_id).map_err(|e| {
        tracing::error!("Suppression du salon échouée: {e:#}");
        "Impossible de supprimer le salon.".to_string()
    })?;
    Ok(view_channels(&state, channels))
}

#[tauri::command]
pub async fn get_favorites(state: State<'_, AppState>) -> Result<Vec<FavoriteTrack>, String> {
    Ok(state.storage.load_favorites())
}

#[tauri::command]
pub async fn toggle_favorite(
    mut track: FavoriteTrack,
    state: State<'_, AppState>,
) -> Result<(bool, Vec<FavoriteTrack>), String> {
    track.file_path = match Uuid::parse_str(&track.id) {
        Ok(id) => state.own_file(id).await,
        Err(_) => None,
    };
    state.storage.toggle_favorite(track).map_err(|e| {
        tracing::error!("Mise à jour des favoris échouée: {e:#}");
        "Impossible de mettre à jour les favoris.".to_string()
    })
}

#[tauri::command]
pub async fn get_user_settings(state: State<'_, AppState>) -> Result<UserSettings, String> {
    Ok(state.storage.load_settings())
}

#[tauri::command]
pub async fn update_user_settings(
    settings: UserSettings,
    state: State<'_, AppState>,
) -> Result<UserSettings, String> {
    let previous = state.storage.load_settings();
    let previous_input = state.input_choice();
    state.storage.save_settings(&settings).map_err(|e| {
        tracing::error!("Enregistrement des réglages échoué: {e:#}");
        "Impossible d'enregistrer les réglages.".to_string()
    })?;

    if state.input_choice() != previous_input {
        state.live.input_changed();
    }
    let hearing = |s: &UserSettings| (s.monitor_input, s.output_device.clone());
    if hearing(&settings) != hearing(&previous) {
        state.live.monitor_changed();
    }

    // Met à jour immédiatement le gain de normalisation audio si un morceau est actif
    let current_source = state
        .room
        .lock()
        .await
        .state()
        .playback
        .current_track
        .as_ref()
        .filter(|t| t.live.is_none())
        .map(|t| t.source.clone());
    if let Some(src) = current_source {
        let gain = compute_normalization_gain(settings.audio_normalization, &src);
        state.audio.lock().await.set_normalization_gain(gain);
    }

    Ok(settings)
}

/// Nom nettoyé de chaque morceau, pour l'affichage. `None` : garder le titre d'origine.
#[tauri::command]
pub async fn get_shown_names(tracks: Vec<Track>) -> Vec<Option<Song>> {
    tracks.iter().map(shown_name).collect()
}

/// Pages que l'interface peut ouvrir. Elle n'envoie que leur nom, jamais une adresse.
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Page {
    Repository,
    Issues,
    PullRequests,
    LatestRelease,
    License,
    ThirdPartyLicenses,
    Kde,
}

impl Page {
    fn url(self) -> &'static str {
        match self {
            Page::Repository => "https://github.com/nujabesk-prog/Your-music-sucks",
            Page::Issues => "https://github.com/nujabesk-prog/Your-music-sucks/issues",
            Page::PullRequests => "https://github.com/nujabesk-prog/Your-music-sucks/pulls",
            Page::LatestRelease => {
                "https://github.com/nujabesk-prog/Your-music-sucks/releases/latest"
            }
            Page::License => "https://github.com/nujabesk-prog/Your-music-sucks/blob/main/LICENSE",
            Page::ThirdPartyLicenses => {
                "https://github.com/nujabesk-prog/Your-music-sucks/blob/main/THIRD-PARTY-LICENSES.txt"
            }
            Page::Kde => "https://kde.org",
        }
    }

    /// Fichier fourni avec l'app, qui remplace la page : il correspond à la version installée.
    fn local_file(self) -> Option<&'static str> {
        match self {
            Page::License => Some("LICENSE.txt"),
            Page::ThirdPartyLicenses => Some("THIRD-PARTY-LICENSES.txt"),
            _ => None,
        }
    }
}

#[tauri::command]
pub async fn open_page(app: AppHandle, page: Page) -> Result<(), String> {
    let url = page.url();
    let file = page
        .local_file()
        .and_then(|name| app.path().resolve(name, BaseDirectory::Resource).ok())
        .filter(|path| path.is_file());
    let target = file.as_ref().and_then(|path| path.to_str()).unwrap_or(url);
    open_in_browser(target).map_err(|err| {
        tracing::warn!("Ouverture du navigateur impossible: {err}");
        format!("Le navigateur ne s'ouvre pas. Adresse de la page : {url}")
    })
}

#[tauri::command]
pub async fn get_lastfm_status(state: State<'_, AppState>) -> Result<LastfmStatus, String> {
    Ok(state.lastfm.status())
}

/// Ouvre la page d'autorisation de last.fm, puis attend l'accord de l'utilisateur en tâche de fond.
#[tauri::command]
pub async fn connect_lastfm(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<LastfmStatus, String> {
    let (page, token, attempt) = state.lastfm.start_connection().await?;
    if let Err(err) = open_in_browser(&page) {
        // Les réglages proposent aussi de copier le lien.
        tracing::warn!("Ouverture du navigateur impossible: {err}");
    }
    tauri::async_runtime::spawn(async move {
        app.state::<AppState>().lastfm.finish_connection(&token, attempt).await;
        emit_status(&app);
        send_waiting(&app);
    });
    Ok(state.lastfm.status())
}

#[tauri::command]
pub async fn cancel_lastfm_connection(state: State<'_, AppState>) -> Result<LastfmStatus, String> {
    state.lastfm.cancel_connection();
    Ok(state.lastfm.status())
}

#[tauri::command]
pub async fn disconnect_lastfm(state: State<'_, AppState>) -> Result<LastfmStatus, String> {
    state.lastfm.disconnect();
    Ok(state.lastfm.status())
}

/// Quitte le salon, ferme l'application et efface toutes ses données (voir `erase`).
#[tauri::command]
pub async fn erase_all_data(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    // `yt-dlp` survivrait à l'application et réécrirait dans le cache.
    let _downloads = state
        .ytdlp_semaphore
        .try_acquire_many(MAX_CONCURRENT_YTDLP_DOWNLOADS as u32)
        .map_err(|_| "Un téléchargement est en cours. Attendez qu'il se termine.".to_string())?;
    // Un enregistrement en cours dans le dossier de l'utilisateur va jusqu'au bout.
    let _saving = state.save_lock.lock().await;

    let (handle, storage) = (app.clone(), state.storage.clone());
    tokio::task::spawn_blocking(move || crate::erase::schedule(&handle, &storage))
        .await
        .map_err(anyhow::Error::from)
        .flatten()
        .map_err(|e| {
            tracing::error!("Effacement des données impossible: {e:#}");
            "Impossible d'effacer les données.".to_string()
        })?;

    // Les autres membres sont prévenus, sans attendre un réseau qui ne répond pas.
    let leaving = leave_room(app.clone(), app.state());
    let _ = tokio::time::timeout(LEAVE_BEFORE_EXIT_TIMEOUT, leaving).await;
    app.exit(0);
    Ok(())
}

#[tauri::command]
pub async fn start_public_directory(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<PublicRoomAnnouncement>, String> {
    let settings = state.storage.load_settings();
    // Identité jetable : l'annuaire reste ouvert pendant l'entrée dans un salon, et deux
    // connexions simultanées avec la même identité se gêneraient sur le relais.
    let secret_key = iroh::SecretKey::generate();
    let mut dir = state.directory.lock().await;
    dir.start(app, secret_key, settings.privacy_relay_only)
        .await
        .map_err(|e| format!("{e:#}"))?;
    Ok(dir.active_rooms().await)
}

#[tauri::command]
pub async fn stop_public_directory(state: State<'_, AppState>) -> Result<(), String> {
    state.directory.lock().await.stop().await;
    Ok(())
}

#[tauri::command]
pub async fn list_public_rooms(
    state: State<'_, AppState>,
) -> Result<Vec<PublicRoomAnnouncement>, String> {
    Ok(state.directory.lock().await.active_rooms().await)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playback_tracker_ignores_duplicates_and_stale_downloads() {
        let (first, second) = (Uuid::new_v4(), Uuid::new_v4());
        let mut tracker = PlaybackTracker::default();
        assert!(tracker.begin(first));
        assert!(!tracker.begin(first));

        // Le morceau change pendant le téléchargement : le premier ne doit plus être chargé.
        assert!(tracker.begin(second));
        tracker.mark_loaded(first);
        assert!(!tracker.is_loaded(first));
        tracker.abandon(first);
        assert!(tracker.is_wanted(second));

        tracker.mark_loaded(second);
        assert!(tracker.is_loaded(second));
        tracker.abandon(second);
        assert!(tracker.begin(second));
    }

    #[test]
    fn local_file_must_be_real_audio_with_an_allowed_extension() {
        let dir = std::env::temp_dir().join(format!("rodillos-add-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dossier");
        let check = |name: &str, bytes: &[u8]| {
            let path = dir.join(name);
            std::fs::write(&path, bytes).expect("écriture");
            verify_shareable_audio(&path).is_ok()
        };
        // Trames MP3 silencieuses valides (128 kbit/s, 44,1 kHz).
        let mut frame = vec![0xFF, 0xFB, 0x90, 0x00];
        frame.resize(417, 0);
        let song = frame.repeat(100);
        // En-têtes de trame plausibles, contenu impossible à décoder.
        frame[4..].fill(0xFF);
        let disguised = frame.repeat(100);

        assert!(check("morceau.MP3", &song));
        assert!(!check("programme.mp3", &disguised));
        assert!(!check("morceau.exe", &song));
        assert!(!check("sans_extension", &song));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
