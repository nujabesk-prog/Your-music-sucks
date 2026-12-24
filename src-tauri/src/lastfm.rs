//! Compte last.fm de l'utilisateur : connexion, morceau en cours et écoutes.
//!
//! Chaque membre relie son propre compte ; rien de ce qui suit ne passe par le salon.
//! La clé de l'application est fournie à la compilation (`LASTFM_API_KEY` et
//! `LASTFM_API_SECRET`). Sans elle, last.fm est annoncé comme indisponible.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::cover_lookup::LOOKUP_USER_AGENT;
use crate::song_names::Song;
use crate::storage::{now_unix_secs, StorageManager};

const API_URL: &str = "https://ws.audioscrobbler.com/2.0/";
const AUTH_PAGE: &str = "https://www.last.fm/api/auth/";

/// Nombre d'écoutes acceptées par last.fm en un seul envoi.
const BATCH_SIZE: usize = 50;
/// Écoutes gardées hors ligne, les plus anciennes étant abandonnées au-delà.
const MAX_WAITING: usize = 1_000;
/// last.fm refuse les écoutes de plus de deux semaines.
const MAX_AGE_SECS: u64 = 14 * 24 * 3_600;

const AUTH_POLL_INTERVAL: Duration = Duration::from_secs(3);
/// Dix minutes pour autoriser l'application dans le navigateur.
const AUTH_POLL_ATTEMPTS: u32 = 200;

/// Codes d'erreur de l'API.
const ERR_INVALID_SESSION: i64 = 9;
const ERR_NOT_AUTHORIZED_YET: i64 = 14;
/// Service, méthode, format, paramètres ou ressource invalides : inutile de réessayer.
const ERR_MALFORMED: &[i64] = &[2, 3, 5, 6, 7];

const UNREACHABLE: &str = "Impossible de joindre last.fm. Réessayez dans un instant.";

/// Écoute à envoyer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scrobble {
    pub song: Song,
    /// Début de l'écoute, en secondes Unix.
    pub started_at: u64,
    pub duration_secs: u64,
    /// Faux si le morceau a été ajouté par un autre membre du salon.
    pub chosen_by_user: bool,
}

/// Compte enregistré dans `lastfm.json`, lisible par l'utilisateur seul.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastfmAccount {
    #[serde(default)]
    pub username: Option<String>,
    /// Absente si last.fm a révoqué l'accès : l'utilisateur doit se reconnecter.
    #[serde(default)]
    pub session_key: Option<String>,
    /// Écoutes pas encore reçues par last.fm.
    #[serde(default)]
    pub waiting: Vec<Scrobble>,
}

/// Morceau en cours vu par last.fm. Sans artiste, il n'a pas été reconnu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CurrentSong {
    pub track_id: Uuid,
    pub title: String,
    pub artist: Option<String>,
}

/// État affiché dans les réglages. Ne contient jamais la clé de session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LastfmStatus {
    /// Faux si cette version a été compilée sans clé last.fm.
    pub available: bool,
    pub username: Option<String>,
    pub needs_reconnect: bool,
    /// Page à ouvrir pour autoriser l'application, pendant une connexion.
    pub auth_url: Option<String>,
    pub waiting: usize,
    pub current: Option<CurrentSong>,
}

struct ApiKeys {
    key: String,
    secret: String,
}

#[derive(Default)]
struct Inner {
    account: LastfmAccount,
    auth_url: Option<String>,
    current: Option<CurrentSong>,
}

#[derive(Debug, PartialEq, Eq)]
enum CallError {
    Api(i64),
    Unreachable,
}

/// Client last.fm partagé par l'application.
pub struct Lastfm {
    http: reqwest::Client,
    api_url: String,
    keys: Option<ApiKeys>,
    storage: StorageManager,
    inner: Mutex<Inner>,
    /// Numéro de la dernière connexion demandée : périme les précédentes.
    attempt: AtomicU64,
    /// Un seul envoi d'écoutes à la fois, pour ne rien envoyer en double.
    sending: tokio::sync::Mutex<()>,
}

impl Lastfm {
    pub fn new(storage: StorageManager) -> Self {
        let given = |value: Option<&str>| {
            value.map(str::trim).filter(|v| !v.is_empty()).map(str::to_string)
        };
        let keys = given(option_env!("LASTFM_API_KEY"))
            .zip(given(option_env!("LASTFM_API_SECRET")))
            .map(|(key, secret)| ApiKeys { key, secret });
        Self::with_api(storage, API_URL.to_string(), keys)
    }

    fn with_api(storage: StorageManager, api_url: String, keys: Option<ApiKeys>) -> Self {
        let http = reqwest::Client::builder()
            .user_agent(LOOKUP_USER_AGENT)
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap_or_default();
        let account = storage.load_lastfm();
        Self {
            http,
            api_url,
            keys,
            storage,
            inner: Mutex::new(Inner {
                account,
                ..Inner::default()
            }),
            attempt: AtomicU64::new(0),
            sending: tokio::sync::Mutex::default(),
        }
    }

    /// Section critique courte, jamais tenue pendant un `await`.
    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn save(&self, account: &LastfmAccount) {
        if let Err(err) = self.storage.save_lastfm(account) {
            tracing::warn!("Enregistrement du compte last.fm échoué: {err:#}");
        }
    }

    pub fn status(&self) -> LastfmStatus {
        let inner = self.inner();
        let account = &inner.account;
        LastfmStatus {
            available: self.keys.is_some(),
            username: account.username.clone(),
            needs_reconnect: account.username.is_some() && account.session_key.is_none(),
            auth_url: inner.auth_url.clone(),
            waiting: account.waiting.len(),
            current: inner.current.clone(),
        }
    }

    /// Vrai si les écoutes sont à relever. Un accès révoqué ne les perd pas : elles attendent.
    pub fn is_active(&self) -> bool {
        self.keys.is_some() && self.inner().account.username.is_some()
    }

    pub fn set_current(&self, current: Option<CurrentSong>) {
        self.inner().current = current;
    }

    /// Commence une connexion. Retourne la page à ouvrir et le numéro à passer à
    /// `finish_connection`.
    pub async fn start_connection(&self) -> Result<(String, String, u64), String> {
        let keys = self
            .keys
            .as_ref()
            .ok_or("last.fm n'est pas disponible dans cette version.")?;
        let attempt = self.attempt.fetch_add(1, Ordering::SeqCst) + 1;
        let answer = self.call("auth.getToken", &[]).await.map_err(|err| {
            tracing::warn!("Jeton last.fm refusé: {err:?}");
            UNREACHABLE.to_string()
        })?;
        let token = answer["token"]
            .as_str()
            .filter(|t| !t.is_empty() && t.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c)))
            .ok_or(UNREACHABLE)?
            .to_string();
        let page = format!("{AUTH_PAGE}?api_key={}&token={token}", keys.key);
        if self.attempt.load(Ordering::SeqCst) == attempt {
            self.inner().auth_url = Some(page.clone());
        }
        Ok((page, token, attempt))
    }

    /// Attend que l'utilisateur autorise l'application. Sans effet si la connexion est
    /// annulée ou recommencée entre-temps.
    pub async fn finish_connection(&self, token: &str, attempt: u64) {
        self.poll_session(token, attempt, AUTH_POLL_INTERVAL).await;
    }

    async fn poll_session(&self, token: &str, attempt: u64, interval: Duration) {
        for _ in 0..AUTH_POLL_ATTEMPTS {
            tokio::time::sleep(interval).await;
            if self.attempt.load(Ordering::SeqCst) != attempt {
                return;
            }
            let answer = self.call("auth.getSession", &[("token", token.to_string())]).await;
            let session = match answer {
                Ok(answer) => answer["session"].clone(),
                Err(CallError::Unreachable | CallError::Api(ERR_NOT_AUTHORIZED_YET)) => continue,
                Err(err) => {
                    tracing::warn!("Connexion à last.fm refusée: {err:?}");
                    break;
                }
            };
            let (Some(name), Some(key)) = (session["name"].as_str(), session["key"].as_str())
            else {
                break;
            };
            let account = {
                let mut inner = self.inner();
                if self.attempt.load(Ordering::SeqCst) != attempt {
                    return;
                }
                inner.auth_url = None;
                // Les écoutes en attente d'un autre compte ne changent pas de propriétaire.
                if inner.account.username.as_deref() != Some(name) {
                    inner.account.waiting.clear();
                }
                inner.account.username = Some(name.to_string());
                inner.account.session_key = Some(key.to_string());
                inner.account.clone()
            };
            self.save(&account);
            return;
        }
        let mut inner = self.inner();
        if self.attempt.load(Ordering::SeqCst) == attempt {
            inner.auth_url = None;
        }
    }

    /// Abandonne la connexion en cours sans toucher au compte déjà relié.
    pub fn cancel_connection(&self) {
        self.attempt.fetch_add(1, Ordering::SeqCst);
        self.inner().auth_url = None;
    }

    /// Oublie le compte et ses écoutes en attente.
    pub fn disconnect(&self) {
        self.cancel_connection();
        let mut inner = self.inner();
        inner.account = LastfmAccount::default();
        inner.current = None;
        self.save(&inner.account);
    }

    /// Affiche le morceau en cours sur le profil. Un échec n'est pas réessayé.
    pub async fn now_playing(&self, song: &Song, duration_secs: u64) {
        let Some(session) = self.inner().account.session_key.clone() else {
            return;
        };
        let mut params = vec![
            ("sk", session.clone()),
            ("artist", song.artist.clone()),
            ("track", song.title.clone()),
        ];
        if let Some(album) = &song.album {
            params.push(("album", album.clone()));
        }
        if duration_secs > 0 {
            params.push(("duration", duration_secs.to_string()));
        }
        if let Err(err) = self.call("track.updateNowPlaying", &params).await {
            tracing::debug!("Morceau en cours non affiché sur last.fm: {err:?}");
            self.note_refused_session(&err, &session);
        }
    }

    /// Met une écoute en attente d'envoi.
    pub fn add(&self, scrobble: Scrobble) {
        let mut inner = self.inner();
        if inner.account.username.is_none() {
            return;
        }
        inner.account.waiting.push(scrobble);
        let excess = inner.account.waiting.len().saturating_sub(MAX_WAITING);
        inner.account.waiting.drain(..excess);
        self.save(&inner.account);
    }

    /// Envoie les écoutes en attente, les plus anciennes d'abord. Garde celles que last.fm n'a
    /// pas pu recevoir.
    pub async fn send_waiting(&self) {
        let _guard = self.sending.lock().await;
        loop {
            let (session, batch) = {
                let mut inner = self.inner();
                let oldest = now_unix_secs().saturating_sub(MAX_AGE_SECS);
                inner.account.waiting.retain(|s| s.started_at >= oldest);
                let Some(session) = inner.account.session_key.clone() else {
                    return;
                };
                let batch: Vec<_> =
                    inner.account.waiting.iter().take(BATCH_SIZE).cloned().collect();
                (session, batch)
            };
            if batch.is_empty() {
                return;
            }
            match self.call("track.scrobble", &scrobble_params(&session, &batch)).await {
                Ok(answer) => {
                    let ignored = &answer["scrobbles"]["@attr"]["ignored"];
                    if ignored.as_u64().is_some_and(|n| n > 0) {
                        tracing::info!("last.fm a écarté {ignored} écoute(s) : {answer}");
                    }
                }
                Err(CallError::Api(code)) if ERR_MALFORMED.contains(&code) => {
                    tracing::warn!("last.fm a refusé {} écoute(s) (erreur {code}).", batch.len());
                }
                Err(err) => {
                    tracing::warn!("Écoutes gardées pour plus tard: {err:?}");
                    self.note_refused_session(&err, &session);
                    return;
                }
            }
            let mut inner = self.inner();
            // Compte changé pendant l'envoi : ses écoutes ont déjà été effacées.
            if inner.account.session_key.as_deref() != Some(&session) {
                return;
            }
            inner.account.waiting.retain(|s| !batch.contains(s));
            self.save(&inner.account);
        }
    }

    fn note_refused_session(&self, err: &CallError, session: &str) {
        if *err != CallError::Api(ERR_INVALID_SESSION) {
            return;
        }
        let mut inner = self.inner();
        if inner.account.session_key.as_deref() == Some(session) {
            inner.account.session_key = None;
            self.save(&inner.account);
        }
    }

    /// Appel signé à l'API. last.fm peut annoncer une erreur avec n'importe quel statut HTTP.
    async fn call(&self, method: &str, params: &[(&str, String)]) -> Result<Value, CallError> {
        let keys = self.keys.as_ref().ok_or(CallError::Unreachable)?;
        let mut form: BTreeMap<&str, &str> =
            params.iter().map(|(name, value)| (*name, value.as_str())).collect();
        form.insert("method", method);
        form.insert("api_key", &keys.key);
        let signature = sign(&form, &keys.secret);
        form.insert("api_sig", &signature);
        form.insert("format", "json");

        // L'erreur réseau contient l'adresse seule : tous les paramètres sont dans le corps.
        let answer = self.http.post(&self.api_url).form(&form).send().await.map_err(|err| {
            tracing::debug!("last.fm injoignable: {err}");
            CallError::Unreachable
        })?;
        let answer: Value = answer.json().await.map_err(|_| CallError::Unreachable)?;
        match answer.get("error").and_then(Value::as_i64) {
            Some(code) => Err(CallError::Api(code)),
            None => Ok(answer),
        }
    }
}

/// Signature de l'API : paramètres triés et mis bout à bout, puis le secret, en MD5.
fn sign(params: &BTreeMap<&str, &str>, secret: &str) -> String {
    let mut hasher = Md5::new();
    for (name, value) in params {
        hasher.update(name);
        hasher.update(value);
    }
    hasher.update(secret);
    hasher.finalize().iter().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    })
}

fn scrobble_params(session: &str, batch: &[Scrobble]) -> Vec<(&'static str, String)> {
    // Les noms « artist[12] » sont construits une fois puis gardés : `call` veut des `&str`.
    static NAMES: std::sync::LazyLock<Vec<[String; 6]>> = std::sync::LazyLock::new(|| {
        (0..BATCH_SIZE)
            .map(|i| {
                ["artist", "track", "timestamp", "album", "duration", "chosenByUser"]
                    .map(|name| format!("{name}[{i}]"))
            })
            .collect()
    });
    let mut params = vec![("sk", session.to_string())];
    for (names, scrobble) in NAMES.iter().zip(batch) {
        let [artist, track, timestamp, album, duration, chosen] = names;
        params.push((artist, scrobble.song.artist.clone()));
        params.push((track, scrobble.song.title.clone()));
        params.push((timestamp, scrobble.started_at.to_string()));
        if let Some(name) = &scrobble.song.album {
            params.push((album, name.clone()));
        }
        if scrobble.duration_secs > 0 {
            params.push((duration, scrobble.duration_secs.to_string()));
        }
        if !scrobble.chosen_by_user {
            params.push((chosen, "0".to_string()));
        }
    }
    params
}

/// Ouvre une page dans le navigateur de l'utilisateur.
pub fn open_in_browser(url: &str) -> std::io::Result<()> {
    let mut command = if cfg!(target_os = "windows") {
        let mut command = Command::new("rundll32");
        command.arg("url.dll,FileProtocolHandler");
        command
    } else if cfg!(target_os = "macos") {
        Command::new("open")
    } else {
        let mut command = Command::new("xdg-open");
        // L'AppImage impose ses bibliothèques, qui empêcheraient le navigateur de démarrer.
        for name in ["LD_LIBRARY_PATH", "LD_PRELOAD", "PYTHONHOME", "PYTHONPATH", "GTK_PATH", "GIO_MODULE_DIR"] {
            command.env_remove(name);
        }
        command
    };
    let mut child = command
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    // Sans cette attente, le processus terminé resterait inscrit dans le système.
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
#[path = "lastfm_tests.rs"]
mod tests;
