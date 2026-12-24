//! Reconnaissance de l'artiste et du titre d'un morceau, pour last.fm.
//!
//! Les étiquettes d'un fichier ou de YouTube Music sont reprises telles quelles. Sinon, le titre
//! de la vidéo est découpé avec les règles de l'extension Web Scrobbler, puis MusicBrainz
//! départage les lectures possibles. MusicBrainz ne fait que corroborer : ses textes ne
//! remplacent jamais ceux du morceau.
//!
//! Règles adaptées de <https://github.com/web-scrobbler/web-scrobbler> et
//! <https://github.com/web-scrobbler/metadata-filter>, sous licence MIT :
//!
//! Copyright © 2010-2023 David Šabata & Web Scrobbler Team
//!
//! Permission is hereby granted, free of charge, to any person obtaining a copy of this software
//! and associated documentation files (the "Software"), to deal in the Software without
//! restriction, including without limitation the rights to use, copy, modify, merge, publish,
//! distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the
//! Software is furnished to do so, subject to the following conditions:
//!
//! The above copyright notice and this permission notice shall be included in all copies or
//! substantial portions of the Software.
//!
//! THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING
//! BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND
//! NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
//! DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
//! OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

use std::sync::LazyLock;

use regex_lite::Regex;
use serde::{Deserialize, Serialize};

use crate::cover_lookup::clean_metadata_field;
use crate::room::{Track, TrackSource};

/// Artiste affiché pour un fichier sans étiquette.
const UNKNOWN_ARTIST: &str = "Artiste inconnu";

/// Séparateurs presque toujours placés entre l'artiste et le titre.
const STRONG_SEPARATORS: &[&str] = &[
    " -- ", "--", " ~ ", " - ", " – ", " — ", " // ", " -", " –", " —", "- ", "– ", "— ",
];
/// Séparateurs fréquents dans un simple titre : à confirmer par MusicBrainz.
const WEAK_SEPARATORS: &[&str] = &[":", "|", "///", "/", "~"];

/// Mots sans rapport avec le nom du morceau. Une parenthèse qui n'a que ceux-là est retirée.
const NOISE_WORDS: &[&str] = &[
    "official", "officiel", "officielle", "oficial", "offizielles", "music", "video", "vidéo",
    "videoclip", "audio", "clip", "lyric", "lyrics", "paroles", "letra", "visualizer",
    "visualiser", "hd", "hq", "4k", "uhd", "1080p", "720p", "remaster", "remastered", "stream",
    "mv", "pv", "m/v", "full", "album", "track", "version", "with", "avec", "explicit", "clean",
    "in", "en", "digital", "new", "upgrade", "color", "coded", "maxi", "vinyl", "vinyle", "rip",
];

/// Mots qui distinguent un remix de l'original : la parenthèse est gardée.
const REMIX_WORDS: &[&str] = &[
    "remix", "mix", "edit", "bootleg", "flip", "rework", "vip", "dub", "mashup", "instrumental",
    "acoustic", "acoustique", "cover", "refix", "extended",
];

/// Nom d'un morceau tel qu'il est envoyé à last.fm.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Song {
    pub artist: String,
    pub title: String,
    #[serde(default)]
    pub album: Option<String>,
}

impl Song {
    fn new(artist: &str, title: &str) -> Option<Self> {
        let (artist, title) = (trim_symbols(artist), trim_symbols(title));
        let named = |text: &str| text.chars().any(char::is_alphanumeric);
        (named(&artist) && named(&title)).then_some(Self {
            artist,
            title,
            album: None,
        })
    }
}

/// Ce que l'on sait d'un morceau avant de consulter MusicBrainz.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reading {
    /// Étiquettes fiables : rien à vérifier.
    Sure(Song),
    /// Lectures possibles, de la plus à la moins probable.
    Guess {
        candidates: Vec<Song>,
        /// Lecture retenue si MusicBrainz n'en confirme aucune.
        fallback: Option<Song>,
    },
}

/// Enregistrement trouvé par MusicBrainz.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownRecording {
    pub title: String,
    /// Nom complet du crédit, puis chaque artiste crédité.
    pub artists: Vec<String>,
}

/// Lit l'artiste et le titre d'un morceau du salon.
pub fn read_track(track: &Track) -> Reading {
    if let Some(song) = track.song.as_ref().filter(|s| is_named(&s.artist) && is_named(&s.title)) {
        return Reading::Sure(song.clone());
    }
    match track.source {
        TrackSource::LocalFile if track.artist != UNKNOWN_ARTIST => {
            match Song::new(&track.artist, &track.title) {
                Some(song) => Reading::Sure(song),
                None => read_video(&track.title, None, false),
            }
        }
        // Sans étiquette, le titre est le nom du fichier : « 01 - Artiste - Titre ».
        TrackSource::LocalFile => read_video(&clean_metadata_field(&track.title), None, false),
        // Sur SoundCloud, le compte est le plus souvent l'artiste lui-même.
        TrackSource::SoundCloud => read_video(&track.title, Some(&track.artist), true),
        TrackSource::YouTube | TrackSource::SpotifyResolved => {
            read_video(&track.title, Some(&track.artist), false)
        }
    }
}

fn is_named(text: &str) -> bool {
    text.chars().any(char::is_alphanumeric)
}

/// Nom à afficher sans rien demander en ligne, ou `None` pour garder le titre d'origine.
pub fn shown_name(track: &Track) -> Option<Song> {
    match read_track(track) {
        Reading::Sure(song) => Some(song),
        Reading::Guess { fallback, .. } => fallback,
    }
}

/// Choisit la première lecture que MusicBrainz connaît, sinon la lecture par défaut.
pub fn corroborate(
    candidates: &[Song],
    fallback: Option<&Song>,
    known: &[KnownRecording],
) -> Option<Song> {
    candidates
        .iter()
        .find(|song| known.iter().any(|recording| is_same_song(song, recording)))
        .or(fallback)
        .cloned()
}

fn is_same_song(song: &Song, recording: &KnownRecording) -> bool {
    let artist = compare_key(&without_guests(&song.artist));
    let title = compare_key(&without_brackets(&song.title));
    !artist.is_empty()
        && !title.is_empty()
        && title == compare_key(&without_brackets(&recording.title))
        && recording
            .artists
            .iter()
            .any(|name| compare_key(&without_guests(name)) == artist)
}

/// Texte réduit à ses lettres et chiffres, sans accents : « Beyoncé » vaut « BEYONCE ».
fn compare_key(text: &str) -> String {
    let lower = text.to_lowercase();
    let lower = lower.strip_prefix("the ").unwrap_or(&lower).replace(" and ", " & ");
    lower
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| fold_accent(c).chars().chain((fold_accent(c).is_empty()).then_some(c)))
        .collect()
}

/// Lettre latine sans son accent, ou texte vide si `c` n'en a pas.
const fn fold_accent(c: char) -> &'static str {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => "a",
        'ç' | 'ć' | 'č' => "c",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ę' | 'ě' => "e",
        'ì' | 'í' | 'î' | 'ï' | 'ī' | 'ı' => "i",
        'ł' => "l",
        'ñ' | 'ń' | 'ň' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => "o",
        'ř' => "r",
        'ś' | 'š' | 'ş' | 'ș' => "s",
        'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' => "u",
        'ý' | 'ÿ' => "y",
        'ź' | 'ż' | 'ž' => "z",
        'æ' => "ae",
        'œ' => "oe",
        'ß' => "ss",
        _ => "",
    }
}

/// Retire « feat. X » d'un nom d'artiste.
pub fn without_guests(artist: &str) -> String {
    static GUESTS: LazyLock<Regex> =
        LazyLock::new(|| rule(r"(?i)\s*[(\[]?\b(feat\.?|ft\.?|featuring)\s.*$"));
    let main = GUESTS.replace(artist, "");
    let main = main.trim();
    if main.is_empty() { artist } else { main }.to_string()
}

/// Retire tout ce qui est entre parenthèses ou crochets, et les invités.
pub fn without_brackets(title: &str) -> String {
    static BRACKETS: LazyLock<Regex> = LazyLock::new(|| rule(r"\s*(\([^)]*\)|\[[^\]]*\])"));
    let bare = without_guests(&BRACKETS.replace_all(title, ""));
    if is_named(&bare) { bare } else { title.trim().to_string() }
}

/// Nom d'artiste tiré d'une chaîne YouTube, et `true` si la chaîne est celle d'un artiste.
fn artist_of_channel(channel: &str) -> (String, bool) {
    static SUFFIX: LazyLock<Regex> =
        LazyLock::new(|| rule(r"(?i)\s+(official|officiel|officielle|music|channel|tv)+$"));
    let channel = channel.trim();
    if let Some(name) = channel.strip_suffix("VEVO") {
        // « PinkFloydVEVO » : les noms de chaînes VEVO n'ont pas d'espaces.
        let mut spaced = String::new();
        let mut previous_is_lower = false;
        for c in name.trim().chars() {
            if previous_is_lower && c.is_uppercase() {
                spaced.push(' ');
            }
            previous_is_lower = c.is_lowercase();
            spaced.push(c);
        }
        return (spaced, true);
    }
    (SUFFIX.replace(channel, "").into_owned(), false)
}

fn read_video(raw_title: &str, channel: Option<&str>, trust_channel: bool) -> Reading {
    // Une chaîne « - Topic » ne met que le titre : « Money - 2011 Remaster » n'a pas d'artiste.
    if let Some(artist) = channel.and_then(|channel| channel.trim().strip_suffix(" - Topic")) {
        let song = Song::new(artist, &clean_title(raw_title));
        return Reading::Guess {
            candidates: song.clone().into_iter().collect(),
            fallback: song,
        };
    }
    let (artist, title, strong) = split_video_title(raw_title);
    let mut candidates = Vec::new();
    let mut fallback = None;

    if let Some(artist) = &artist {
        let artist = without_guests(&clean_title(artist));
        let title = clean_title(&title);
        let as_read = Song::new(&artist, &title);
        if strong {
            fallback.clone_from(&as_read);
        }
        candidates.extend(as_read);
        // « Titre - Artiste » : seulement si MusicBrainz le confirme.
        candidates.extend(Song::new(&without_guests(&title), &artist));
        // « Genre : Artiste - Titre »
        if let Some((_, artist)) = artist.rsplit_once(" : ").filter(|_| strong) {
            candidates.extend(Song::new(artist, &title));
        }
    }
    if let Some(channel) = channel {
        let (channel_artist, is_artist) = artist_of_channel(channel);
        let whole_title = Song::new(&channel_artist, &clean_title(&strip_title_prefix(raw_title)));
        if fallback.is_none() && (is_artist || trust_channel) {
            fallback.clone_from(&whole_title);
        }
        candidates.extend(whole_title);
    }
    if artist.is_none() && fallback.is_none() {
        candidates.extend(guess_without_separator(&strip_title_prefix(raw_title)));
    }
    Reading::Guess {
        candidates,
        fallback,
    }
}

/// Lectures d'un titre sans séparateur, à n'envoyer que si MusicBrainz les confirme.
fn guess_without_separator(title: &str) -> Vec<Song> {
    static MIDDLE: LazyLock<Regex> = LazyLock::new(|| rule(r"^([^()]+)\(([^()]+)\)([^()]+)$"));

    // « Titre (Official Video) Artiste », ou l'inverse.
    if let Some(found) = MIDDLE.captures(title).filter(|found| is_noise(&found[2], true)) {
        let (left, right) = (&found[1], &found[3]);
        return [Song::new(right, left), Song::new(left, right)].into_iter().flatten().collect();
    }
    Vec::new()
}

#[allow(clippy::expect_used)]
fn rule(pattern: &str) -> Regex {
    Regex::new(pattern).expect("expression régulière fixe")
}

/// Retire « [Genre] » et le numéro de piste au début d'un titre.
fn strip_title_prefix(title: &str) -> String {
    static GENRE: LazyLock<Regex> = LazyLock::new(|| rule(r"^(\[[^\]]+\]|【[^】]+】)\s*-*\s*"));
    // « A1. » ou « 01. », mais pas « Dr. Dre » ni « Mr. Oizo ».
    static NUMBER: LazyLock<Regex> =
        LazyLock::new(|| rule(r"^\s*([a-zA-Z]|[a-zA-Z]{1,2}[1-9]|[0-9]{1,2})\.\s+"));
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let without_genre = GENRE.replace(&title, "");
    // « [Titre entier] » reste tel quel.
    let title = if is_named(&without_genre) { &without_genre } else { title.as_str() };
    NUMBER.replace(title, "").into_owned()
}

/// Découpe un titre de vidéo. Le booléen est faux si la coupure est douteuse.
fn split_video_title(raw: &str) -> (Option<String>, String, bool) {
    static PREPARE: LazyLock<Vec<(Regex, &str)>> = LazyLock::new(|| {
        [
            (r"-\s*([「【『])", "$1"),
            (r"(?i)[(［【][^(［【]*?\b(Music Video|MV|PV)\b.*?[】］)]", ""),
            (r"[(［【](オリジナル|東方).*?[】］)]+", ""),
            (r"(?i)(Music Video|MV|PV)([「［【『』】］」])", "$2"),
            (r"(?i)\s+(MV|PV)$", ""),
        ]
        .map(|(pattern, target)| (rule(pattern), target))
        .into()
    });
    // Artiste "Titre", puis Artiste「Titre」
    static QUOTED: LazyLock<[Regex; 2]> = LazyLock::new(|| {
        [
            rule(r#"^(.+?)[\s:—–-]+["“](.+?)["”]"#),
            rule(r"^(.+?)[『｢「](.+?)[」｣』]"),
        ]
    });
    // Titre (by Artiste), Titre (cover by Artiste), mais pas « (prod. by X) »
    static BY: LazyLock<Regex> =
        LazyLock::new(|| rule(r"(?i)([^-–—]+?)\s+\((?:cover(?:ed)?\s+|performed\s+)?by\s+([^)]+)\)"));
    static JAPANESE: LazyLock<Regex> = LazyLock::new(|| rule(r"^(.+?)【(.+?)】"));

    let mut title = strip_title_prefix(raw);
    for (pattern, target) in PREPARE.iter() {
        title = pattern.replace(&title, *target).into_owned();
    }

    let pair = |artist: &str, track: &str| (Some(artist.to_string()), track.to_string());
    for pattern in QUOTED.iter() {
        if let Some(found) = pattern.captures(&title) {
            let (artist, track) = pair(&found[1], &found[2]);
            return (artist, track, true);
        }
    }
    if let Some(found) = BY.captures(&title) {
        let (artist, track) = pair(&found[2], &found[1]);
        return (artist, track, true);
    }
    for (separators, strong) in [(STRONG_SEPARATORS, true), (WEAK_SEPARATORS, false)] {
        for separator in separators {
            if let Some((artist, track)) = title.split_once(separator) {
                if is_named(artist) && is_named(track) {
                    let (artist, track) = pair(artist, track);
                    return (artist, track, strong);
                }
            }
        }
    }
    if let Some(found) = JAPANESE.captures(&title) {
        let (artist, track) = pair(&found[1], &found[2]);
        return (artist, track, true);
    }
    (None, title, false)
}

fn trim_symbols(text: &str) -> String {
    text.trim_matches(|c: char| c.is_whitespace() || "/,:;~-–—\"“”|".contains(c))
        .to_string()
}

/// Retire d'un titre de vidéo « (Official Video) », « [HD] », « | Chaîne », etc.
fn clean_title(raw: &str) -> String {
    static BRACKETS: LazyLock<Regex> =
        LazyLock::new(|| rule(r"\(([^()]*)\)|\[([^\]]*)\]|【([^】]*)】|（([^）]*)）"));
    static RULES: LazyLock<Vec<(Regex, &str)>> = LazyLock::new(|| {
        [
            r"\*+\s?\S+\s?\*+$",
            r"(?i)\.(avi|wmv|mpg|mpeg|flv|mp4)$",
            r"(?i)\s[-–—|]\s(of+icial\s*|of+iciel\s*)?((music|lyrics?|hd)\s*)?(video|audio|visuali[sz]er|clip)(\s+of+iciel)?$",
            r"(?i)\s(of+icial|of+iciel)\s+((music|lyrics?|hd)\s+)?(video|audio|visuali[sz]er|clip)$",
            r"(?i)\s(vid[ée]o\s?)?clip\sof+ici[ae]l.*$",
            r"(?i)\s(hd|hq)\s+(vinyle?|audio|sound|rip)$",
            r"(?i)\svinyle?\s+rip$",
            r"\s(HD|HQ|4K)$",
            r"\s[-–—]\s(19|20)[0-9]{2}$",
            r"\s\|\s.*$",
        ]
        .map(|pattern| (rule(pattern), ""))
        .into()
    });
    static WHOLE_QUOTE: LazyLock<Regex> = LazyLock::new(|| rule(r#"^["“](.+)["”]$"#));

    // « Titre [Label] 1996 » : une année seule n'est retirée qu'après une parenthèse, car elle
    // peut faire partie du titre.
    static YEAR_AFTER_BRACKET: LazyLock<Regex> =
        LazyLock::new(|| rule(r"([)\]])\s*(?:19|20)[0-9]{2}\s*$"));
    // « #Artiste #Titre #Clip » : un seul mot-dièse peut être le titre, comme « #SELFIE ».
    static HASHTAGS: LazyLock<Regex> =
        LazyLock::new(|| rule(r"(?:\s+#[^\s#0-9][^\s#]*){2,}\s*$"));

    let untagged = HASHTAGS.replace(raw, "");
    let dated = YEAR_AFTER_BRACKET.replace(&untagged, "$1");
    let mut title = BRACKETS
        .replace_all(&dated, |found: &regex_lite::Captures| {
            let round = found.get(1).is_some();
            let inner = (1..=4).find_map(|i| found.get(i)).map_or("", |m| m.as_str());
            if is_noise(inner, round) {
                String::new()
            } else {
                found[0].to_string()
            }
        })
        .into_owned();
    for (pattern, target) in RULES.iter() {
        let cleaned = pattern.replace(title.trim(), *target).into_owned();
        // Une règle ne doit jamais effacer tout le titre.
        if is_named(&cleaned) {
            title = cleaned;
        }
    }
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let title = WHOLE_QUOTE.replace(&title, "$1").into_owned();
    if is_named(&title) {
        trim_symbols(&title)
    } else {
        trim_symbols(raw)
    }
}

/// Vrai si le contenu d'une parenthèse n'apprend rien sur le morceau.
fn is_noise(inner: &str, round: bool) -> bool {
    let lower = inner.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| c.is_whitespace() || ",.-–|+&".contains(c))
        .filter(|word| !word.is_empty())
        .collect();
    let is_year = |word: &str| word.len() == 4 && word.chars().all(|c| c.is_ascii_digit());
    if words.iter().any(|word| REMIX_WORDS.contains(word)) {
        return false;
    }
    if !round {
        // Entre crochets : genre, label ou qualité, rarement une partie du titre.
        return !(lower.starts_with("feat") || lower.starts_with("ft"));
    }
    let is_live = matches!(words.first(), Some(&"live")) || lower == "en vivo" || lower == "en direct";
    is_live
        || words.last() == Some(&"version")
        || words
            .iter()
            .all(|word| NOISE_WORDS.contains(word) || is_year(word))
}

#[cfg(test)]
#[path = "song_names_tests.rs"]
mod tests;
