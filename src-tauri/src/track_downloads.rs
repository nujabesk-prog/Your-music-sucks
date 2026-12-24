//! Réception des morceaux du salon : un seul transfert par morceau, qu'il soit préchargé ou
//! déjà attendu par la lecture.

use std::path::PathBuf;
use std::str::FromStr;
use std::time::Duration;

use iroh::EndpointId;
use tauri::{AppHandle, Manager};
use tokio::sync::watch;
use uuid::Uuid;

use crate::commands::AppState;
use crate::incoming::{Arrival, IncomingFile};
use crate::p2p::{sanitize_audio_ext, BlobTransfers};
use crate::room::{DownloadProgress, Track};

/// Rythme auquel un transfert vérifie que son morceau est encore dans le salon.
const RELEVANCE_CHECK: Duration = Duration::from_secs(1);

type Outcome = Option<Result<PathBuf, String>>;

/// Réception en cours d'un morceau.
#[derive(Clone)]
pub struct TrackDownload {
    pub progress: watch::Receiver<DownloadProgress>,
    /// Lecture possible avant la fin, si le format s'y prête.
    pub file: Option<IncomingFile>,
    outcome: watch::Receiver<Outcome>,
}

impl TrackDownload {
    /// Attend la fin du transfert, contrôle du contenu compris.
    pub async fn finished(&mut self) -> Result<PathBuf, String> {
        match self.outcome.wait_for(Option::is_some).await.as_deref() {
            Ok(Some(outcome)) => outcome.clone(),
            _ => Err("Réception interrompue.".to_string()),
        }
    }
}

/// Reçoit `track`, ou rejoint son transfert déjà en cours.
pub async fn start_download(app: &AppHandle, track: &Track) -> Result<TrackDownload, String> {
    let state = app.state::<AppState>();
    let hash = track.blob_hash.clone().ok_or("Morceau sans fichier.")?;
    sanitize_audio_ext(track.file_ext.as_deref().unwrap_or_default())
        .map_err(|_| "Fichier audio non pris en charge.".to_string())?;
    let (transfers, host) = {
        let p2p = state.p2p.lock().await;
        (p2p.transfers(), p2p.host_endpoint_id())
    };
    let transfers = transfers.ok_or("Aucune session active.")?;
    let mut providers: Vec<EndpointId> = EndpointId::from_str(&track.added_by).into_iter().collect();
    providers.extend(host.filter(|host| !providers.contains(host)));

    let mut downloads = state.downloads();
    if let Some(running) = downloads.get(&track.id) {
        return Ok(running.clone());
    }
    let (progress_tx, progress) = watch::channel(DownloadProgress::default());
    let (arrival_tx, arrival) = watch::channel(Arrival::default());
    let (outcome_tx, outcome) = watch::channel(None);
    let download = TrackDownload {
        progress,
        file: transfers.incoming_file(&hash, track.file_ext.as_deref(), arrival),
        outcome,
    };
    downloads.insert(track.id, download.clone());
    drop(downloads);

    let (app, track) = (app.clone(), track.clone());
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let received = tokio::select! {
            received = receive(&app, &transfers, &hash, &track, providers, &progress_tx) => received,
            never = follow(&transfers, &hash, &arrival_tx) => match never {},
            () = until_unwanted(&app, track.id) => Err("Morceau passé.".to_string()),
        };
        match &received {
            Ok(path) => {
                // Le suivi s'arrête avec le transfert, parfois avant le dernier bloc.
                let size = std::fs::metadata(path).map_or(0, |meta| meta.len());
                arrival_tx.send_modify(|arrival| {
                    arrival.available = size;
                    arrival.size = size;
                });
                state.remember_track_file(&track, path.clone()).await;
            }
            Err(_) => {
                // Ce qui a été reçu en partie ne sert plus : le ménage de session l'efface.
                transfers.release(&hash);
                arrival_tx.send_modify(|arrival| arrival.failed = true);
            }
        }
        {
            // Salon quitté puis rejoint : l'entrée peut être celle d'un transfert plus récent.
            let mut downloads = state.downloads();
            let own = |d: &TrackDownload| outcome_tx.subscribe().same_channel(&d.outcome);
            if downloads.get(&track.id).is_some_and(own) {
                downloads.remove(&track.id);
            }
        }
        outcome_tx.send_replace(Some(received));
        // Le morceau peut encore être lu depuis le stockage de session : l'arrivée reste connue.
        arrival_tx.closed().await;
    });
    Ok(download)
}

async fn receive(
    app: &AppHandle,
    transfers: &BlobTransfers,
    hash: &str,
    track: &Track,
    providers: Vec<EndpointId>,
    progress: &watch::Sender<DownloadProgress>,
) -> Result<PathBuf, String> {
    let cache_dir = app.state::<AppState>().storage.blobs_cache_dir();
    let ext = track.file_ext.as_deref();
    transfers
        .download_blob_to_file(hash, providers, &cache_dir, track.id, ext, Some(progress))
        .await
        .map_err(|err| err.to_string())
}

async fn follow(
    transfers: &BlobTransfers,
    hash: &str,
    arrival: &watch::Sender<Arrival>,
) -> std::convert::Infallible {
    transfers.follow(hash, arrival).await;
    std::future::pending().await
}

/// Se termine quand le morceau a quitté le salon : continuer ralentirait le suivant.
/// Un morceau que l'utilisateur garde dans son dossier est reçu jusqu'au bout.
async fn until_unwanted(app: &AppHandle, track_id: Uuid) {
    let state = app.state::<AppState>();
    let mut absences = 0;
    // Deux absences de suite : un état du salon plus ancien peut arriver en retard.
    while absences < 2 {
        tokio::time::sleep(RELEVANCE_CHECK).await;
        let present = {
            let room = state.room.lock().await;
            let rs = room.state();
            let current = rs.playback.current_track.iter();
            current.chain(&rs.queue).any(|track| track.id == track_id)
        };
        if present || state.storage.load_settings().keep_tracks == Some(true) {
            absences = 0;
        } else {
            absences += 1;
        }
    }
}
