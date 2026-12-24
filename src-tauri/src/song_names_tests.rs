use super::*;
use crate::room::{AudioFormat, AudioQuality};

fn track(source: TrackSource, title: &str, artist: &str) -> Track {
    Track {
        id: uuid::Uuid::new_v4(),
        title: title.to_string(),
        artist: artist.to_string(),
        duration_ms: 200_000,
        source,
        quality: AudioQuality::new(AudioFormat::Opus, None, None, None),
        song: None,
        source_url: None,
        cover_url: None,
        cover_hash: None,
        cover_ext: None,
        blob_hash: None,
        file_ext: None,
        live: None,
        added_by: "peer".to_string(),
        added_by_name: "Jules".to_string(),
    }
}

/// Lecture retenue sans l'aide de MusicBrainz.
fn unaided(source: TrackSource, title: &str, artist: &str) -> Option<(String, String)> {
    let song = match read_track(&track(source, title, artist)) {
        Reading::Sure(song) => Some(song),
        Reading::Guess { fallback, .. } => fallback,
    };
    song.map(|s| (s.artist, s.title))
}

fn aided(title: &str, channel: &str, known: &[(&str, &str)]) -> Option<(String, String)> {
    let known: Vec<_> = known
        .iter()
        .map(|(artist, title)| KnownRecording {
            title: (*title).to_string(),
            artists: vec![(*artist).to_string()],
        })
        .collect();
    let Reading::Guess { candidates, fallback } =
        read_track(&track(TrackSource::YouTube, title, channel))
    else {
        panic!("un titre de vidéo se vérifie");
    };
    corroborate(&candidates, fallback.as_ref(), &known).map(|s| (s.artist, s.title))
}

fn pair(artist: &str, title: &str) -> Option<(String, String)> {
    Some((artist.to_string(), title.to_string()))
}

/// Cas repris des tests de Web Scrobbler (`tests/content/util.test.ts`).
#[test]
fn reads_the_titles_web_scrobbler_reads() {
    for title in [
        "Artist - Track",
        "[Genre] Artist - Track",
        "【Genre】 Artist - Track",
        "1. Artist - Track",
        "01. Artist - Track",
        "99. Artist - Track",
        " 1. Artist - Track",
        "C1. Artist - Track",
        "A. Artist - Track",
        "AB2. Artist - Track",
        "Artist \"Track\"",
        "Artist「Track」",
        "Track (by Artist)",
        "Track (cover by Artist) Studio",
        "Original Artist - Track (cover by Artist)",
        "Artist - \"Track\"",
        "Artist: \"Track\"",
        "Artist - Track【MV】",
        "Artist「Track」【Whatever MV】",
        "Artist - Track【MV Whatever】",
        "Artist - Track(MV)",
        "Artist - Track MV",
        "ArtistMV「Track」",
        "ArtistMV【Track】",
        "ArtistMV『Track』",
        "Artist「TrackMV」",
        "Artist『TrackPV』",
        "Artist - Track (PV)",
        "Artist - Track(Whatever PV)",
        "Artist - Track【オリジナル】",
        "Artist【Track】【オリジナルWhatever】",
        "Artist「Track」【東方Whatever】",
        "Artist - 「Track」",
        "Artist -『Track』",
        "Artist -【Track】",
        "Artist -Track-【Official Video】",
    ] {
        assert_eq!(unaided(TrackSource::YouTube, title, "x"), pair("Artist", "Track"), "{title}");
    }
    for (title, artist, track) in [
        ("100. Artist - Track", "100. Artist", "Track"),
        ("1A. Artist - Track", "1A. Artist", "Track"),
        ("Artist - TrackMV", "Artist", "TrackMV"),
        ("Artist - Omvei", "Artist", "Omvei"),
        ("Artist - Oppvakt", "Artist", "Oppvakt"),
        ("Artist - Track(feat.Artist2)［Music Video］", "Artist", "Track(feat.Artist2)"),
    ] {
        assert_eq!(unaided(TrackSource::YouTube, title, "x"), pair(artist, track), "{title}");
    }
}

#[test]
fn reads_common_video_titles() {
    for (title, artist, track) in [
        ("Daft Punk - Around The World (Official Music Video Remastered)", "Daft Punk", "Around The World"),
        ("Queen – Bohemian Rhapsody (Official Video Remastered)", "Queen", "Bohemian Rhapsody"),
        ("Dr. Dre - Still D.R.E. (Official Music Video) ft. Snoop Dogg", "Dr. Dre", "Still D.R.E. ft. Snoop Dogg"),
        ("Mr. Oizo - Flat Beat (Official Video)", "Mr. Oizo", "Flat Beat"),
        ("Stromae - Alors On Danse (Clip Officiel)", "Stromae", "Alors On Danse"),
        ("Indochine - L'aventurier (Clip officiel HD)", "Indochine", "L'aventurier"),
        ("Orelsan - La Quête [CLIP OFFICIEL]", "Orelsan", "La Quête"),
        ("Orelsan - Basique - Clip officiel", "Orelsan", "Basique"),
        ("Radiohead - Creep | Live at Reading", "Radiohead", "Creep"),
        ("ACDC - Thunderstruck HD", "ACDC", "Thunderstruck"),
        ("Nas - N.Y. State of Mind (Official Audio)", "Nas", "N.Y. State of Mind"),
        ("Flume - Never Be Like You (feat. Kai) [Official Video]", "Flume", "Never Be Like You (feat. Kai)"),
        ("Jamie xx ft. Romy - Loud Places", "Jamie xx", "Loud Places"),
        ("Tame Impala - The Less I Know The Better (Four Tet Remix)", "Tame Impala", "The Less I Know The Better (Four Tet Remix)"),
        ("Moderat - Bad Kingdom [DJ Koze Remix]", "Moderat", "Bad Kingdom [DJ Koze Remix]"),
        ("Metro Boomin - Track Name (prod. by Someone)", "Metro Boomin", "Track Name (prod. by Someone)"),
        ("Artist - (Baby Come Back)", "Artist", "(Baby Come Back)"),
        ("Eminem - Lose Yourself [HD]", "Eminem", "Lose Yourself"),
        ("Blur - Song 2 (2012 Remaster)", "Blur", "Song 2"),
        ("Jay-Z - 99 Problems", "Jay-Z", "99 Problems"),
        ("The Prodigy - Smack My Bitch Up (Official Video) (4K)", "The Prodigy", "Smack My Bitch Up"),
    ] {
        assert_eq!(unaided(TrackSource::YouTube, title, "x"), pair(artist, track), "{title}");
    }
}

#[test]
fn trusts_tags_and_artist_channels() {
    assert_eq!(
        unaided(TrackSource::LocalFile, "Dogs (2018 Remix)", "Pink Floyd"),
        pair("Pink Floyd", "Dogs (2018 Remix)")
    );
    assert_eq!(
        unaided(TrackSource::LocalFile, "03 - Pink Floyd - Pigs", UNKNOWN_ARTIST),
        pair("Pink Floyd", "Pigs")
    );
    assert_eq!(unaided(TrackSource::LocalFile, "enregistrement", UNKNOWN_ARTIST), None);
    assert_eq!(
        unaided(TrackSource::YouTube, "Money", "Pink Floyd - Topic"),
        pair("Pink Floyd", "Money")
    );
    assert_eq!(
        unaided(TrackSource::YouTube, "Money (Official Audio)", "PinkFloydVEVO"),
        pair("Pink Floyd", "Money")
    );
    assert_eq!(
        unaided(TrackSource::SoundCloud, "Nightcall", "Kavinsky"),
        pair("Kavinsky", "Nightcall")
    );

    let mut tagged = track(TrackSource::YouTube, "Money (Lyrics)", "Une chaîne");
    let song = Song {
        artist: "Pink Floyd".to_string(),
        title: "Money".to_string(),
        album: Some("The Dark Side of the Moon".to_string()),
    };
    tagged.song = Some(song.clone());
    assert_eq!(read_track(&tagged), Reading::Sure(song));
}

#[test]
fn musicbrainz_only_settles_doubts() {
    // Titre avant l'artiste : corrigé seulement si MusicBrainz le confirme.
    let known = [("Daft Punk", "One More Time")];
    assert_eq!(aided("One More Time - Daft Punk", "x", &known), pair("Daft Punk", "One More Time"));
    assert_eq!(aided("One More Time - Daft Punk", "x", &[]), pair("One More Time", "Daft Punk"));

    // Le texte du morceau est gardé, pas celui de MusicBrainz.
    let known = [("Beyoncé", "Halo (album version)")];
    assert_eq!(aided("BEYONCE - Halo (Official Video)", "x", &known), pair("BEYONCE", "Halo"));

    // Sans séparateur, la chaîne d'un inconnu ne passe pour un artiste que si c'est confirmé.
    assert_eq!(aided("Bohemian Rhapsody", "Queen Official", &[]), None);
    let known = [("Queen", "Bohemian Rhapsody")];
    assert_eq!(aided("Bohemian Rhapsody", "Queen Official", &known), pair("Queen", "Bohemian Rhapsody"));

    // Séparateur douteux : rien n'est envoyé au hasard.
    assert_eq!(aided("Mon voyage : épisode 3", "Un vlogueur", &[]), None);
    assert_eq!(aided("AC/DC Thunderstruck", "x", &[("Autre", "Chose")]), None);

    // Un artiste invité ne gêne pas la comparaison.
    let known = [("Dr. Dre feat. Snoop Dogg", "Still D.R.E.")];
    assert_eq!(aided("Still D.R.E. - Dr. Dre", "x", &known), pair("Dr. Dre", "Still D.R.E."));
}

#[test]
fn odd_titles_never_panic_or_yield_empty_names() {
    for title in ["", " - ", "()", "[]", "【】", "- -", "\"\"", "🎵", "(Official Video)", "é—", "東京 - 「」"] {
        for channel in ["", " ", "VEVO", " - Topic"] {
            for source in [TrackSource::YouTube, TrackSource::SoundCloud, TrackSource::LocalFile] {
                if let Some((artist, title)) = unaided(source, title, channel) {
                    assert!(is_named(&artist) && is_named(&title));
                }
            }
        }
    }
}

/// Titres relevés sur YouTube.
#[test]
fn drops_years_hashtags_and_rip_notes_around_the_name() {
    for (title, artist, track) in [
        ("[Acid Techno] Brain 3 - Acid Fly (Robot Mix) [Brain Recordings] 1996", "Brain 3", "Acid Fly (Robot Mix)"),
        ("Tomoko Aran - I'm In Love [Warner Bros. Records] 1983", "Tomoko Aran", "I'm In Love"),
        ("Phyzix - MADA (Official Video) 2024", "Phyzix", "MADA"),
        ("Akhenaton - La Face B - 1995 (MAXI)", "Akhenaton", "La Face B"),
        ("Ecsta - Deal [1994] HQ Vinyl", "Ecsta", "Deal"),
        ("Paul HZ - Tiens moi (Clip Officiel) #PaulHZ #TiensMoi #ChansonFrançaise", "Paul HZ", "Tiens moi"),
        // Ici, l'année ou le mot-dièse est le titre.
        ("The Smashing Pumpkins - 1979", "The Smashing Pumpkins", "1979"),
        ("Bowling For Soup - 1985 (Official Video)", "Bowling For Soup", "1985"),
        ("Charli xcx - 1999 (with Troye Sivan)", "Charli xcx", "1999 (with Troye Sivan)"),
        ("Bryan Adams - Summer of 1969", "Bryan Adams", "Summer of 1969"),
        ("The Chainsmokers - #SELFIE (Official Music Video)", "The Chainsmokers", "#SELFIE"),
        ("Stromae - Quand c'est ? #1", "Stromae", "Quand c'est ? #1"),
    ] {
        assert_eq!(unaided(TrackSource::YouTube, title, "x"), pair(artist, track), "{title}");
    }
}

#[test]
fn unseparated_titles_are_sent_only_once_confirmed() {
    for (title, artist, track) in [
        ("NOT SURE (Official Music Video) Cheema Y", "Cheema Y", "NOT SURE"),
        ("Cheema Y (Official Music Video) NOT SURE", "Cheema Y", "NOT SURE"),
    ] {
        assert_eq!(aided(title, "x", &[(artist, track)]), pair(artist, track), "{title}");
        assert_eq!(aided(title, "x", &[]), None, "{title}");
    }
    // La chaîne d'un artiste passe avant ce que l'on devine du titre.
    let title = "Halo (Official Video) Live";
    assert_eq!(aided(title, "BeyoncéVEVO", &[("Live", "Halo")]), pair("Beyoncé", "Halo Live"));
    // Un invité n'est jamais pris pour l'artiste.
    let known = [("Snoop Dogg", "Still D.R.E.")];
    assert_eq!(aided("Still D.R.E. ft. Snoop Dogg", "Un fan", &known), None);
    // Un genre placé devant l'artiste n'est retiré que si c'est confirmé.
    let title = "Rare Black Metal Band : Rhan Tegoth - Ad infinitum";
    let known = [("Rhan Tegoth", "Ad infinitum")];
    assert_eq!(aided(title, "x", &known), pair("Rhan Tegoth", "Ad infinitum"));
    assert_eq!(aided(title, "x", &[]), pair("Rare Black Metal Band : Rhan Tegoth", "Ad infinitum"));
}

#[test]
fn shown_names_keep_the_original_when_in_doubt() {
    let shown = |source, title: &str, artist: &str| {
        shown_name(&track(source, title, artist)).map(|s| (s.artist, s.title))
    };
    let title = "Orelsan - La Quête [CLIP OFFICIEL]";
    assert_eq!(shown(TrackSource::YouTube, title, "Une chaîne"), pair("Orelsan", "La Quête"));
    assert_eq!(shown(TrackSource::YouTube, "Mon voyage : épisode 3", "Un vlogueur"), None);
    assert_eq!(shown(TrackSource::LocalFile, "enregistrement", UNKNOWN_ARTIST), None);
    // Les étiquettes d'un fichier ne sont pas retouchées.
    let title = "Dogs - Live [HD]";
    assert_eq!(shown(TrackSource::LocalFile, title, "Pink Floyd"), pair("Pink Floyd", title));
    // Une chaîne « - Topic » ne met jamais l'artiste dans le titre.
    let title = "Money - 2011 Remaster";
    assert_eq!(shown(TrackSource::YouTube, title, "Pink Floyd - Topic"), pair("Pink Floyd", title));
}
