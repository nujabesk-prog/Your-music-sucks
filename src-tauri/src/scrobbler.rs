//! Relève ce que l'utilisateur entend vraiment et l'envoie à last.fm.

use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager};
use uuid::Uuid;

use crate::commands::AppState;
use crate::lastfm::{CurrentSong, Scrobble};
use crate::room::{PlaybackStatus, Track};
use crate::song_names::{corroborate, read_track, Reading, Song};
use crate::storage::now_unix_secs;

pub const EVENT_LASTFM_STATUS: &str = "lastfm:status-updated";

/// Assez court pour compter juste, assez long pour ne rien coûter au processeur.
const TICK: Duration = Duration::from_secs(2);
/// Temps maximal compté entre deux relevés : un ordinateur en veille n'écoute rien.
const MAX_COUNTED: Duration = Duration::from_secs(4);
/// Délai entre deux essais quand last.fm n'a pas reçu des écoutes.
const RETRY: Duration = Duration::from_secs(300);

/// Règles de last.fm : plus de 30 s, écouté à moitié ou pendant 4 minutes.
const MIN_DURATION_MS: u64 = 30_000;
const MAX_NEEDED: Duration = Duration::from_secs(240);

/// Écoute du morceau en cours.
struct Listening {
    track_id: Uuid,
    duration_ms: u64,
    chosen_by_user: bool,
    started_at: u64,
    heard: Duration,
    last_tick: Instant,
    song: Recognition,
    done: bool,
}

enum Recognition {
    Searching(tauri::async_runtime::JoinHandle<Option<Song>>),
    Found(Song),
    Unknown,
}

/// Morceau passé : sa recherche s'arrête, sinon elle l'annoncerait à la place du suivant.
impl Drop for Recognition {
    fn drop(&mut self) {
        if let Self::Searching(task) = self {
            task.abort();
        }
    }
}

/// Temps d'écoute à partir duquel un morceau compte, ou `None` s'il est trop court.
fn needed_time(duration_ms: u64) -> Option<Duration> {
    match duration_ms {
        // Durée inconnue : seule la règle des quatre minutes s'applique.
        0 => Some(MAX_NEEDED),
        1..=MIN_DURATION_MS => None,
        _ => Some(Duration::from_millis(duration_ms / 2).min(MAX_NEEDED)),
    }
}

impl Listening {
    fn new(track: &Track, chosen_by_user: bool, song: Recognition) -> Self {
        Self {
            track_id: track.id,
            duration_ms: track.duration_ms,
            chosen_by_user,
            started_at: now_unix_secs(),
            heard: Duration::ZERO,
            last_tick: Instant::now(),
            song,
            done: false,
        }
    }

    /// Ajoute le temps passé depuis le dernier relevé, si le morceau joue.
    fn tick(&mut self, now: Instant, hearing: bool) {
        let elapsed = now.saturating_duration_since(self.last_tick);
        self.last_tick = now;
        if hearing {
            self.heard += elapsed.min(MAX_COUNTED);
        }
    }

    fn is_heard_enough(&self) -> bool {
        needed_time(self.duration_ms).is_some_and(|needed| self.heard >= needed)
    }

    /// Écoute à envoyer, une seule fois, dès que le morceau a été assez écouté et reconnu.
    fn take_scrobble(&mut self) -> Option<Scrobble> {
        let Recognition::Found(song) = &self.song else {
            return None;
        };
        if self.done || !self.is_heard_enough() {
            return None;
        }
        self.done = true;
        Some(Scrobble {
            song: song.clone(),
            started_at: self.started_at,
            duration_secs: self.duration_ms / 1_000,
            chosen_by_user: self.chosen_by_user,
        })
    }
}

pub fn emit_status(app: &AppHandle) {
    let _ = app.emit(EVENT_LASTFM_STATUS, app.state::<AppState>().lastfm.status());
}

/// Envoie les écoutes en attente sans retenir l'appelant.
pub fn send_waiting(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        app.state::<AppState>().lastfm.send_waiting().await;
        emit_status(&app);
    });
}

/// Reconnaît le morceau, puis l'annonce comme morceau en cours.
fn recognize(app: AppHandle, track: Track) -> Recognition {
    Recognition::Searching(tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let song = match read_track(&track) {
            Reading::Sure(song) => Some(song),
            Reading::Guess { candidates, fallback } => {
                let known = state.cover_lookup.find_recordings(&candidates, fallback.is_none()).await;
                corroborate(&candidates, fallback.as_ref(), &known)
            }
        };
        if let Some(song) = &song {
            state.lastfm.now_playing(song, track.duration_ms / 1_000).await;
        }
        song
    }))
}

/// Boucle unique de l'application. Ne fait rien tant qu'aucun compte n'est relié.
pub fn spawn_scrobbler(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(TICK);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut listening: Option<Listening> = None;
        let mut last_try: Option<Instant> = None;
        loop {
            interval.tick().await;
            let state = app.state::<AppState>();
            if !state.lastfm.is_active() {
                listening = None;
                continue;
            }
            let now = Instant::now();
            if last_try.is_none_or(|at| now.duration_since(at) >= RETRY) {
                last_try = Some(now);
                if state.lastfm.status().waiting > 0 {
                    send_waiting(&app);
                }
            }

            let (active_id, current) = {
                let room = state.room.lock().await;
                let room = room.state();
                let active = room.playback.current_track.as_ref();
                let playing = active
                    .filter(|track| track.live.is_none())
                    .filter(|_| room.playback.status == PlaybackStatus::Playing)
                    .map(|track| (track.clone(), track.added_by == room.local_peer_id));
                (active.map(|track| track.id), playing)
            };
            // Morceau passé ou salon quitté. Une écoute déjà valable attend encore sa recherche.
            if listening.as_ref().is_some_and(|l| {
                active_id != Some(l.track_id) && (l.done || !l.is_heard_enough())
            }) {
                listening = None;
                state.lastfm.set_current(None);
                emit_status(&app);
            }
            let hearing = match &current {
                Some((track, _)) => {
                    let audio = state.audio.lock().await;
                    audio.is_playing() && !audio.playback_ended() && state.tracker().is_loaded(track.id)
                }
                None => false,
            };

            if let Some((track, chosen_by_user)) = current.filter(|_| hearing) {
                if listening.as_ref().is_none_or(|l| l.track_id != track.id) {
                    state.lastfm.set_current(None);
                    let song = recognize(app.clone(), track.clone());
                    listening = Some(Listening::new(&track, chosen_by_user, song));
                    emit_status(&app);
                    continue;
                }
            }
            let Some(listened) = listening.as_mut() else {
                continue;
            };
            listened.tick(now, hearing);

            if let Recognition::Searching(task) = &mut listened.song {
                if task.inner().is_finished() {
                    let song = task.await.ok().flatten();
                    let title = {
                        let room = state.room.lock().await;
                        let track = room.state().playback.current_track.as_ref();
                        track.filter(|t| t.id == listened.track_id).map(|t| t.title.clone())
                    };
                    state.lastfm.set_current(match &song {
                        Some(song) => Some(CurrentSong {
                            track_id: listened.track_id,
                            title: song.title.clone(),
                            artist: Some(song.artist.clone()),
                        }),
                        None => title.map(|title| CurrentSong {
                            track_id: listened.track_id,
                            title,
                            artist: None,
                        }),
                    });
                    listened.song = song.map_or(Recognition::Unknown, Recognition::Found);
                    emit_status(&app);
                }
            }
            if let Some(scrobble) = listened.take_scrobble() {
                state.lastfm.add(scrobble);
                send_waiting(&app);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listening(duration_ms: u64) -> Listening {
        Listening {
            track_id: Uuid::new_v4(),
            duration_ms,
            chosen_by_user: true,
            started_at: 1_000,
            heard: Duration::ZERO,
            last_tick: Instant::now(),
            song: Recognition::Found(Song {
                artist: "Artiste".to_string(),
                title: "Titre".to_string(),
                album: None,
            }),
            done: false,
        }
    }

    fn listen(listened: &mut Listening, secs: u64, hearing: bool) -> usize {
        (0..secs / 2)
            .filter(|_| {
                listened.tick(listened.last_tick + TICK, hearing);
                listened.take_scrobble().is_some()
            })
            .count()
    }

    #[test]
    fn follows_lastfm_rules() {
        assert_eq!(needed_time(30_000), None);
        assert_eq!(needed_time(31_000), Some(Duration::from_millis(15_500)));
        assert_eq!(needed_time(3_600_000), Some(MAX_NEEDED));
        assert_eq!(needed_time(0), Some(MAX_NEEDED));
    }

    #[test]
    fn counts_only_time_really_heard_and_once() {
        let mut listened = listening(200_000);
        assert_eq!(listen(&mut listened, 98, true), 0);
        // Une pause ne compte pas.
        assert_eq!(listen(&mut listened, 600, false), 0);
        assert_eq!(listen(&mut listened, 200, true), 1);
        // Même morceau encore en cours : pas de seconde écoute.
        assert_eq!(listen(&mut listened, 400, true), 0);
    }

    #[test]
    fn a_sleeping_computer_hears_nothing() {
        let mut listened = listening(200_000);
        listened.tick(listened.last_tick + Duration::from_secs(8 * 3_600), true);
        assert_eq!(listened.heard, MAX_COUNTED);
    }

    #[tokio::test]
    async fn a_skipped_song_is_no_longer_searched() {
        struct Stopped(Option<tokio::sync::oneshot::Sender<()>>);
        impl Drop for Stopped {
            fn drop(&mut self) {
                let _ = self.0.take().map(|stopped| stopped.send(()));
            }
        }
        let (sender, stopped) = tokio::sync::oneshot::channel();
        let guard = Stopped(Some(sender));
        let mut listened = listening(200_000);
        listened.song = Recognition::Searching(tauri::async_runtime::spawn(async move {
            let _guard = guard;
            std::future::pending().await
        }));
        drop(listened);
        let stopped = tokio::time::timeout(Duration::from_secs(5), stopped).await;
        assert!(stopped.is_ok(), "la recherche continue");
    }

    #[test]
    fn unrecognized_songs_are_never_sent() {
        let mut listened = listening(200_000);
        listened.song = Recognition::Unknown;
        assert_eq!(listen(&mut listened, 400, true), 0);
    }
}
