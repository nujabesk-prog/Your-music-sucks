//! Recherche en ligne asynchrone de pochettes en repli (MusicBrainz + Cover Art Archive).
//!
//! Fonctionne exclusivement côté émetteur local lorsque l'option `online_cover_lookup` est
//! activée et qu'un fichier local n'a aucune pochette intégrée.
//!
//! Sécurité & politesse :
//! - Zéro URL externe stockée dans `Track.cover_url` : les octets téléchargés sont validés
//!   par *magic bytes* (`cover_art::validate_cover_bytes`) puis publiés via `iroh-blobs`.
//! - Un seul appel en vol à la fois + cadence minimale de 1,1 s entre requêtes MusicBrainz.
//! - Cache mémoire négatif borné (200 entrées, TTL 1 h).
//! - Politique de redirection stricte (HTTPS uniquement, max 4 redirections, hôtes autorisés,
//!   rejet des IP littérales et des identifiants `user:pass@`).
//! - Lecture par morceaux bornée (256 Ko JSON, 5 Mo image).

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use reqwest::redirect::Policy;
use serde::Deserialize;
use url::{Host, Url};
use uuid::Uuid;

use crate::cover_art::{validate_cover_bytes, ValidatedCover, MAX_COVER_SIZE_BYTES};
use crate::song_names::{without_brackets, without_guests, KnownRecording, Song};

/// User-Agent descriptif envoyé à MusicBrainz / Cover Art Archive.
pub const LOOKUP_USER_AGENT: &str = "YourMusicSucks/0.2";

/// Longueur maximale par champ de métadonnées nettoyé.
pub const MAX_FIELD_LEN: usize = 120;

/// Plafond strict de lecture JSON pour la réponse MusicBrainz (256 Ko).
pub const MAX_MB_JSON_BYTES: usize = 256 * 1024;

/// Même plafond pour une recherche d'enregistrements, qui liste aussi leurs albums (4 Mo).
pub const MAX_RECORDINGS_JSON_BYTES: usize = 4 * 1024 * 1024;

/// Nombre maximal de redirections HTTP autorisées.
pub const MAX_REDIRECTS: usize = 4;

/// Cadence minimale entre deux requêtes MusicBrainz.
pub const MIN_MB_REQUEST_INTERVAL: Duration = Duration::from_millis(1_100);

/// Attentes entre deux essais d'une recherche d'enregistrements.
const RECORDING_RETRY_WAITS: &[Duration] = &[
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(10),
    Duration::from_secs(20),
    Duration::from_secs(40),
    Duration::from_secs(60),
];
/// Essais accordés quand une lecture par défaut existe déjà.
const RECORDING_QUICK_RETRIES: usize = 3;

/// Timeouts réseau courts.
pub const LOOKUP_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
pub const LOOKUP_REQUEST_TIMEOUT: Duration = Duration::from_secs(12);

/// Paramètres du cache mémoire négatif borné.
pub const NEGATIVE_CACHE_MAX_ENTRIES: usize = 200;
pub const NEGATIVE_CACHE_TTL: Duration = Duration::from_secs(3_600);

const AUDIO_EXTENSIONS: &[&str] = &[
    ".flac", ".wav", ".aiff", ".aif", ".alac", ".mp3", ".ogg", ".oga", ".opus", ".m4a", ".aac",
    ".webm", ".wma", ".ape", ".wv",
];

const BRACKET_NOISE_PATTERNS: &[&str] = &[
    "original mix",
    "extended mix",
    "radio edit",
    "club mix",
    "dub mix",
    "vip",
    "remaster",
    "remastered",
    "web",
    "flac",
    "wav",
    "16bit",
    "24bit",
    "16-bit",
    "24-bit",
    "44.1khz",
    "48khz",
    "96khz",
    "320kbps",
    "lossless",
    "official audio",
    "official video",
];

const STANDALONE_NOISE_TOKENS: &[&str] = &[
    "web", "flac", "wav", "16bit", "24bit", "16-bit", "24-bit", "44.1khz", "48khz", "96khz",
    "320kbps",
];

const GENERIC_TERMS: &[&str] = &[
    "track",
    "untitled",
    "audio",
    "demo",
    "piste",
    "test",
    "unknown",
    "artiste inconnu",
    "morceau sans titre",
    "recording",
    "song",
    "new",
];

/// Requête de recherche nettoyée et prête à être soumise à MusicBrainz.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoverLookupQuery {
    pub artist: Option<String>,
    pub title: Option<String>,
    pub album: Option<String>,
    pub lucene_query: String,
    pub cache_key: String,
}

/// Construit une requête de recherche propre à partir des métadonnées ou du nom de fichier.
/// Retourne `None` si les informations sont vides, trop courtes (< 3 caractères utiles) ou génériques.
pub fn build_lookup_query(
    raw_artist: Option<&str>,
    raw_title: Option<&str>,
    raw_album: Option<&str>,
    file_path: Option<&Path>,
) -> Option<CoverLookupQuery> {
    let mut artist = raw_artist
        .map(clean_metadata_field)
        .filter(|s| !is_generic_or_too_short(s));
    let mut title = raw_title
        .map(clean_metadata_field)
        .filter(|s| !is_generic_or_too_short(s));
    let album = raw_album
        .map(clean_metadata_field)
        .filter(|s| !is_generic_or_too_short(s));

    // Repli sur le nom de fichier si titre absent ou générique
    if title.is_none() {
        if let Some(stem) = file_path
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
        {
            let cleaned_file = clean_metadata_field(stem);
            if !is_generic_or_too_short(&cleaned_file) {
                title = Some(cleaned_file);
            }
        }
    }

    // Si l'artiste est absent mais le titre est de la forme "Artiste - Titre", sépare les deux
    if artist.is_none() {
        if let Some(ref full_title) = title {
            if let Some((left, right)) = full_title.split_once(" - ") {
                let left_clean = clean_metadata_field(left);
                let right_clean = clean_metadata_field(right);
                if !is_generic_or_too_short(&left_clean) && !is_generic_or_too_short(&right_clean) {
                    artist = Some(left_clean);
                    title = Some(right_clean);
                }
            }
        }
    }

    if artist.is_none() && title.is_none() && album.is_none() {
        return None;
    }

    // Construit la requête Lucene pour `/ws/2/release/`
    let lucene_query = match (artist.as_deref(), album.as_deref(), title.as_deref()) {
        (Some(a), Some(al), _) => {
            format!(
                "release:\"{}\" AND artist:\"{}\"",
                escape_lucene_phrase(al),
                escape_lucene_phrase(a)
            )
        }
        (None, Some(al), _) => format!("release:\"{}\"", escape_lucene_phrase(al)),
        (Some(a), None, Some(t)) => {
            format!(
                "release:\"{}\" AND artist:\"{}\"",
                escape_lucene_phrase(t),
                escape_lucene_phrase(a)
            )
        }
        (None, None, Some(t)) => format!("release:\"{}\"", escape_lucene_phrase(t)),
        (Some(a), None, None) => format!("artist:\"{}\"", escape_lucene_phrase(a)),
        (None, None, None) => return None,
    };

    let cache_key = format!(
        "{}|{}|{}",
        artist.as_deref().unwrap_or("").to_ascii_lowercase(),
        album.as_deref().unwrap_or("").to_ascii_lowercase(),
        title.as_deref().unwrap_or("").to_ascii_lowercase()
    );

    Some(CoverLookupQuery {
        artist,
        title,
        album,
        lucene_query,
        cache_key,
    })
}

/// Nettoie un champ de métadonnées ou un nom de fichier.
pub fn clean_metadata_field(raw: &str) -> String {
    // 1. Supprime les caractères de contrôle et remplace les underscores par des espaces
    let mut s: String = raw
        .chars()
        .filter(|c| !c.is_control())
        .map(|c| if c == '_' { ' ' } else { c })
        .collect();
    s = s.trim().to_string();

    // 2. Retire l'extension audio connue en fin de chaîne
    let lower = s.to_ascii_lowercase();
    for ext in AUDIO_EXTENSIONS {
        if lower.ends_with(ext) && s.len() > ext.len() {
            s.truncate(s.len() - ext.len());
            break;
        }
    }

    // 3. Retire les numéros de piste en tête (`01 - `, `A1 `, `1-02 - `, `02. `)
    s = strip_leading_track_number(&s);

    // 4. Retire les mentions parasites entre parenthèses/crochets
    s = strip_noise_brackets(&s);

    // 5. Retire les jetons techniques isolés (`WEB`, `FLAC`, `24bit`, `44.1khz`, etc.)
    let filtered_tokens: Vec<&str> = s
        .split_whitespace()
        .filter(|tok| {
            let trimmed = tok.trim_matches(|c: char| matches!(c, '-' | '–' | '/' | '|' | ','));
            if trimmed.is_empty() {
                return true;
            }
            let lower_tok = trimmed.to_ascii_lowercase();
            !STANDALONE_NOISE_TOKENS.contains(&lower_tok.as_str())
        })
        .collect();
    s = filtered_tokens.join(" ");

    // 6. Normalise les espaces multiples et retire les séparateurs résiduels aux extrémités
    let collapsed = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed
        .trim_matches(|c: char| c.is_whitespace() || matches!(c, '-' | '–' | '|' | '/'))
        .trim();

    trimmed.chars().take(MAX_FIELD_LEN).collect()
}

fn strip_leading_track_number(input: &str) -> String {
    let s = input.trim_start();
    let bytes = s.as_bytes();

    // Cas vinyle : `A1 - `, `B2. `, `A1 `
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1].is_ascii_digit()
        && is_track_prefix_sep(bytes[2])
    {
        return trim_prefix_separators(&s[2..]).to_string();
    }

    // Cas disque-piste : `1-02 - `, `01-02. `
    let mut i = 0;
    while i < bytes.len() && i < 2 && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i > 0 && i < bytes.len() && bytes[i] == b'-' {
        let mut j = i + 1;
        while j < bytes.len() && j < i + 3 && bytes[j].is_ascii_digit() {
            j += 1;
        }
        if j > i + 1 && j < bytes.len() && is_track_prefix_sep(bytes[j]) {
            return trim_prefix_separators(&s[j..]).to_string();
        }
    }

    // Cas numérique simple : `01 - `, `01. `, `01 `, `1 - `, `1. `
    if i > 0 && i < bytes.len() {
        let sep = bytes[i];
        let rest = &s[i..];
        let is_explicit_sep = sep == b'.'
            || sep == b'-'
            || rest.starts_with(" - ")
            || rest.starts_with(" – ");
        // Pour un simple espace (`01 Title`), exige 2 chiffres afin de ne pas tronquer `7 Nation Army`
        let is_two_digit_space = i == 2 && sep == b' ';
        if is_explicit_sep || is_two_digit_space {
            return trim_prefix_separators(rest).to_string();
        }
    }

    s.to_string()
}

const fn is_track_prefix_sep(b: u8) -> bool {
    matches!(b, b' ' | b'-' | b'.' | b'_')
}

fn trim_prefix_separators(s: &str) -> &str {
    s.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '-' | '–' | '.' | '_'))
}

fn strip_noise_brackets(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        let open = chars[i];
        if open == '(' || open == '[' {
            let close = if open == '(' { ')' } else { ']' };
            if let Some(rel_end) = chars[i + 1..].iter().position(|&c| c == close) {
                let end = i + 1 + rel_end;
                let inner: String = chars[i + 1..end].iter().collect();
                if is_noise_bracket_content(&inner) {
                    out.push(' ');
                    i = end + 1;
                    continue;
                }
            }
        }
        out.push(open);
        i += 1;
    }

    out
}

fn is_noise_bracket_content(inner: &str) -> bool {
    let normalized = inner
        .to_ascii_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if normalized.is_empty() {
        return true;
    }
    BRACKET_NOISE_PATTERNS
        .iter()
        .any(|pattern| normalized.contains(pattern))
}

fn is_generic_or_too_short(s: &str) -> bool {
    let useful_chars = s.chars().filter(|c| c.is_alphanumeric()).count();
    if useful_chars < 3 {
        return true;
    }
    let lower = s.trim().to_ascii_lowercase();
    if GENERIC_TERMS.contains(&lower.as_str()) {
        return true;
    }
    // Ex. "track 01", "piste 3", "demo 2"
    let parts: Vec<&str> = lower.split_whitespace().collect();
    if parts.len() == 2
        && GENERIC_TERMS.contains(&parts[0])
        && parts[1].chars().all(|c| c.is_ascii_digit())
    {
        return true;
    }
    false
}

fn escape_lucene_phrase(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for c in input.chars() {
        if matches!(c, '"' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Valide strictement qu'un `mbid` est un UUID canonique au format `8-4-4-4-12`.
pub fn validate_mbid(raw: &str) -> Option<String> {
    if raw.len() != 36 || raw != raw.trim() {
        return None;
    }
    let bytes = raw.as_bytes();
    for (idx, &b) in bytes.iter().enumerate() {
        if matches!(idx, 8 | 13 | 18 | 23) {
            if b != b'-' {
                return None;
            }
        } else if !b.is_ascii_hexdigit() {
            return None;
        }
    }
    let parsed = Uuid::parse_str(raw).ok()?;
    Some(parsed.hyphenated().to_string())
}

/// Vérifie qu'un hôte DNS en minuscules est strictement autorisé pour la recherche de pochette.
pub fn is_allowed_lookup_host(domain: &str) -> bool {
    if domain.is_empty()
        || domain.starts_with('.')
        || domain.ends_with('.')
        || domain.contains("..")
    {
        return false;
    }
    let host = domain.to_ascii_lowercase();
    if host == "musicbrainz.org" || host == "coverartarchive.org" || host == "archive.org" {
        return true;
    }
    host.ends_with(".archive.org") && host.len() > ".archive.org".len()
}

/// Valide une URL de requête ou de redirection :
/// - `https` uniquement,
/// - sans `user:pass@`,
/// - sans port non standard,
/// - sans adresse IP littérale,
/// - hôte strictement dans la liste autorisée.
pub fn is_allowed_lookup_url(url: &Url) -> bool {
    if url.scheme() != "https" {
        return false;
    }
    if !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    if url.port().is_some() {
        return false;
    }
    match url.host() {
        Some(Host::Domain(domain)) => is_allowed_lookup_host(domain),
        _ => false,
    }
}

/// Accumulateur de flux par morceaux appliquant un plafond strict
/// (en-tête `Content-Length` + taille cumulée réelle).
#[derive(Debug)]
pub struct BoundedPayloadReader {
    max_bytes: usize,
    buf: Vec<u8>,
}

impl BoundedPayloadReader {
    pub fn new(content_length: Option<u64>, max_bytes: usize) -> Result<Self, &'static str> {
        if content_length.is_some_and(|len| len > max_bytes as u64) {
            return Err("Payload trop volumineux");
        }
        let initial_cap = content_length
            .map(|l| (l as usize).min(max_bytes).min(64 * 1024))
            .unwrap_or(0);
        Ok(Self {
            max_bytes,
            buf: Vec::with_capacity(initial_cap),
        })
    }

    pub fn push_chunk(&mut self, chunk: &[u8]) -> Result<(), &'static str> {
        if self.buf.len().saturating_add(chunk.len()) > self.max_bytes {
            return Err("Payload trop volumineux");
        }
        self.buf.extend_from_slice(chunk);
        Ok(())
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.buf
    }
}

async fn read_response_bounded(
    mut response: reqwest::Response,
    max_bytes: usize,
) -> Result<Vec<u8>, &'static str> {
    let mut reader = BoundedPayloadReader::new(response.content_length(), max_bytes)?;
    while let Some(chunk) = response.chunk().await.map_err(|_| "Erreur lecture réseau")? {
        reader.push_chunk(&chunk)?;
    }
    Ok(reader.into_bytes())
}

/// Cache mémoire borné des recherches infructueuses récentes (évite les boucles réseau).
#[derive(Debug)]
pub struct NegativeLookupCache {
    max_entries: usize,
    ttl: Duration,
    entries: HashMap<String, Instant>,
}

impl Default for NegativeLookupCache {
    fn default() -> Self {
        Self::new(NEGATIVE_CACHE_MAX_ENTRIES, NEGATIVE_CACHE_TTL)
    }
}

impl NegativeLookupCache {
    pub fn new(max_entries: usize, ttl: Duration) -> Self {
        Self {
            max_entries: max_entries.max(1),
            ttl,
            entries: HashMap::new(),
        }
    }

    /// Supprime toutes les entrées expirées à l'instant `now`.
    pub fn prune_expired(&mut self, now: Instant) {
        let ttl = self.ttl;
        self.entries
            .retain(|_, inserted_at| now.saturating_duration_since(*inserted_at) < ttl);
    }

    /// Retourne `true` si la clé est présente et non expirée.
    pub fn is_cached_miss(&mut self, key: &str, now: Instant) -> bool {
        self.prune_expired(now);
        self.entries
            .get(key)
            .is_some_and(|&ts| now.saturating_duration_since(ts) < self.ttl)
    }

    /// Enregistre un échec en garantissant que la taille ne dépasse jamais `max_entries`.
    pub fn record_miss(&mut self, key: String, now: Instant) {
        self.prune_expired(now);
        if !self.entries.contains_key(&key) && self.entries.len() >= self.max_entries {
            if let Some(oldest_key) = self
                .entries
                .iter()
                .min_by_key(|(_, ts)| *ts)
                .map(|(k, _)| k.clone())
            {
                self.entries.remove(&oldest_key);
            }
        }
        self.entries.insert(key, now);
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }
}

#[derive(Debug, Deserialize)]
struct MbSearchResponse {
    #[serde(default)]
    releases: Vec<MbRelease>,
}

#[derive(Debug, Deserialize)]
struct MbRelease {
    id: String,
}

#[derive(Debug, Deserialize)]
struct MbRecordings {
    #[serde(default)]
    recordings: Vec<MbRecording>,
}

#[derive(Debug, Deserialize)]
struct MbRecording {
    title: String,
    #[serde(default, rename = "artist-credit")]
    artist_credit: Vec<MbCredit>,
}

#[derive(Debug, Deserialize)]
struct MbCredit {
    name: String,
    #[serde(default)]
    joinphrase: String,
}

/// Requête Lucene couvrant toutes les lectures possibles d'un titre.
fn recording_query(songs: &[Song]) -> Option<String> {
    let clauses: Vec<String> = songs
        .iter()
        .map(|song| {
            format!(
                "(recording:\"{}\" AND artist:\"{}\")",
                escape_lucene_phrase(&without_brackets(&song.title)),
                escape_lucene_phrase(&without_guests(&song.artist))
            )
        })
        .collect();
    (!clauses.is_empty()).then(|| clauses.join(" OR "))
}

fn parse_recordings(json: &[u8]) -> Option<Vec<KnownRecording>> {
    let found: MbRecordings = serde_json::from_slice(json).ok()?;
    let recordings = found.recordings.into_iter().map(|recording| {
        let credit = &recording.artist_credit;
        let whole = credit.iter().map(|c| format!("{}{}", c.name, c.joinphrase)).collect();
        KnownRecording {
            title: recording.title,
            artists: std::iter::once(whole)
                .chain(credit.iter().map(|c| c.name.clone()))
                .collect(),
        }
    });
    Some(recordings.collect())
}

/// Service asynchrone de recherche de pochettes MusicBrainz / Cover Art Archive.
pub struct CoverLookupService {
    client: Option<reqwest::Client>,
    in_flight: Arc<tokio::sync::Semaphore>,
    last_mb_call: Arc<tokio::sync::Mutex<Option<Instant>>>,
    negative_cache: Arc<tokio::sync::Mutex<NegativeLookupCache>>,
}

impl Default for CoverLookupService {
    fn default() -> Self {
        Self::new()
    }
}

impl CoverLookupService {
    pub fn new() -> Self {
        let redirect_policy = Policy::custom(|attempt| {
            if attempt.previous().len() >= MAX_REDIRECTS {
                return attempt.error("trop de redirections");
            }
            if !is_allowed_lookup_url(attempt.url()) {
                return attempt.error("redirection hors liste autorisée");
            }
            attempt.follow()
        });

        let client = reqwest::Client::builder()
            .user_agent(LOOKUP_USER_AGENT)
            .connect_timeout(LOOKUP_CONNECT_TIMEOUT)
            .timeout(LOOKUP_REQUEST_TIMEOUT)
            .redirect(redirect_policy)
            .build()
            .ok();

        Self {
            client,
            in_flight: Arc::new(tokio::sync::Semaphore::new(1)),
            last_mb_call: Arc::new(tokio::sync::Mutex::new(None)),
            negative_cache: Arc::new(tokio::sync::Mutex::new(NegativeLookupCache::default())),
        }
    }

    /// Exécute une recherche en deux étapes (MusicBrainz -> Cover Art Archive) et renvoie
    /// une pochette validée par *magic bytes*, ou `None` silencieusement en cas d'échec.
    pub async fn lookup_cover(&self, query: &CoverLookupQuery) -> Option<ValidatedCover> {
        let client = self.client.as_ref()?;

        // 1. Vérifie le cache négatif borné avant de prendre le verrou réseau
        {
            let mut cache = self.negative_cache.lock().await;
            if cache.is_cached_miss(&query.cache_key, Instant::now()) {
                return None;
            }
        }

        // 2. Un seul appel en vol à la fois + cadence minimale 1,1 s entre requêtes MusicBrainz
        let Ok(_permit) = self.in_flight.acquire().await else {
            return None;
        };

        // Re-vérifie le cache négatif après attente du sémaphore
        {
            let mut cache = self.negative_cache.lock().await;
            if cache.is_cached_miss(&query.cache_key, Instant::now()) {
                return None;
            }
        }

        self.wait_for_mb_turn().await;

        let result = self.fetch_validated_cover(client, query).await;
        if result.is_none() {
            self.negative_cache
                .lock()
                .await
                .record_miss(query.cache_key.clone(), Instant::now());
        }
        result
    }

    async fn wait_for_mb_turn(&self) {
        let mut last_call = self.last_mb_call.lock().await;
        if let Some(prev) = *last_call {
            let elapsed = prev.elapsed();
            if elapsed < MIN_MB_REQUEST_INTERVAL {
                tokio::time::sleep(MIN_MB_REQUEST_INTERVAL - elapsed).await;
            }
        }
        *last_call = Some(Instant::now());
    }

    /// Cherche en une requête les enregistrements qui correspondent à l'une des lectures d'un
    /// titre. Liste vide si MusicBrainz n'en connaît aucun ou ne répond toujours pas après
    /// plusieurs essais : il se dit souvent occupé, et rien ne presse avant la moitié du morceau.
    ///
    /// `patient` prolonge les essais, quand rien ne sera envoyé sans cette confirmation.
    pub async fn find_recordings(&self, songs: &[Song], patient: bool) -> Vec<KnownRecording> {
        let Some(query) = recording_query(songs) else {
            return Vec::new();
        };
        let retries = if patient { RECORDING_RETRY_WAITS.len() } else { RECORDING_QUICK_RETRIES };
        for wait in &RECORDING_RETRY_WAITS[..retries] {
            if let Some(found) = self.fetch_recordings(&query).await {
                return found;
            }
            tokio::time::sleep(*wait).await;
        }
        self.fetch_recordings(&query).await.unwrap_or_default()
    }

    async fn fetch_recordings(&self, query: &str) -> Option<Vec<KnownRecording>> {
        let client = self.client.as_ref()?;
        let _permit = self.in_flight.acquire().await.ok()?;
        self.wait_for_mb_turn().await;
        let response = client
            .get("https://musicbrainz.org/ws/2/recording/")
            .header(reqwest::header::ACCEPT, "application/json")
            .query(&[("fmt", "json"), ("limit", "8"), ("query", query)])
            .send()
            .await
            .ok()?;
        if !response.status().is_success() {
            return None;
        }
        let json = read_response_bounded(response, MAX_RECORDINGS_JSON_BYTES)
            .await
            .ok()?;
        parse_recordings(&json)
    }

    async fn fetch_validated_cover(
        &self,
        client: &reqwest::Client,
        query: &CoverLookupQuery,
    ) -> Option<ValidatedCover> {
        // Étape 1 : Recherche release MusicBrainz (JSON plafonné à 256 Ko)
        let mb_resp = client
            .get("https://musicbrainz.org/ws/2/release/")
            .header(reqwest::header::ACCEPT, "application/json")
            .query(&[
                ("fmt", "json"),
                ("limit", "3"),
                ("query", query.lucene_query.as_str()),
            ])
            .send()
            .await
            .ok()?;

        if !mb_resp.status().is_success() {
            return None;
        }

        let json_bytes = read_response_bounded(mb_resp, MAX_MB_JSON_BYTES)
            .await
            .ok()?;
        let parsed: MbSearchResponse = serde_json::from_slice(&json_bytes).ok()?;

        // Extrait le premier MBID strictement valide (UUID canonique)
        let valid_mbid = parsed
            .releases
            .iter()
            .find_map(|r| validate_mbid(&r.id))?;

        // Étape 2 : Téléchargement Cover Art Archive (redirections filtrées, max 5 Mo)
        let cover_url = Url::parse(&format!(
            "https://coverartarchive.org/release/{valid_mbid}/front-500"
        ))
        .ok()?;
        if !is_allowed_lookup_url(&cover_url) {
            return None;
        }

        let img_resp = client.get(cover_url).send().await.ok()?;
        if !img_resp.status().is_success() {
            return None;
        }

        let img_bytes = read_response_bounded(img_resp, MAX_COVER_SIZE_BYTES)
            .await
            .ok()?;

        // Zéro confiance réseau : validation stricte par magic bytes (JPEG/PNG/WebP uniquement)
        validate_cover_bytes(img_bytes)
    }
}

#[cfg(test)]
#[path = "cover_lookup_tests.rs"]
mod tests;
