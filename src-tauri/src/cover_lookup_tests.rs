use std::path::Path;
use std::time::{Duration, Instant};

use url::Url;

use super::*;

#[test]
fn clean_metadata_strips_track_numbers_noise_and_extensions() {
    assert_eq!(
        clean_metadata_field("01 - Daft Punk - Veridis Quo (Original Mix) [WEB FLAC 24bit].flac"),
        "Daft Punk - Veridis Quo"
    );
    assert_eq!(
        clean_metadata_field("A1_Aphex_Twin_-_Windowlicker_(Extended Mix)_44.1khz.wav"),
        "Aphex Twin - Windowlicker"
    );
    assert_eq!(
        clean_metadata_field("02. Justice - Genesis (2022 Remastered) WEB 16bit.mp3"),
        "Justice - Genesis"
    );
    assert_eq!(
        clean_metadata_field("1-03 - Radiohead - Everything In Its Right Place (Radio Edit) [VIP].flac"),
        "Radiohead - Everything In Its Right Place"
    );

    // Contrôle et troncature à 120 caractères max
    let noisy = format!("{}a\0\n\t", "x".repeat(150));
    let cleaned = clean_metadata_field(&noisy);
    assert_eq!(cleaned.chars().count(), MAX_FIELD_LEN);
    assert!(!cleaned.chars().any(|c| c.is_control()));
}

#[test]
fn build_lookup_query_rejects_short_and_generic_names() {
    let rejected = [
        "track",
        "Track 01.wav",
        "untitled.mp3",
        "audio.flac",
        "demo.wav",
        "piste 3.mp3",
        "test.flac",
        "ab.mp3",
        "01 - .flac",
        "   ",
    ];
    for name in rejected {
        assert!(
            build_lookup_query(None, Some(name), None, Some(Path::new(name))).is_none(),
            "'{name}' aurait dû être rejeté"
        );
    }

    // Extraction artiste/titre depuis nom de fichier lorsque les tags sont absents
    let q = build_lookup_query(
        Some("Artiste inconnu"),
        Some("01 - Daft Punk - Around The World (Original Mix) [24bit WEB]"),
        None,
        Some(Path::new("01 - Daft Punk - Around The World (Original Mix).flac")),
    )
    .expect("requête valide");
    assert_eq!(q.artist.as_deref(), Some("Daft Punk"));
    assert_eq!(q.title.as_deref(), Some("Around The World"));
    assert!(q.lucene_query.contains("Daft Punk"));
    assert!(q.lucene_query.contains("Around The World"));
}

#[test]
fn validate_mbid_accepts_strict_uuid_and_rejects_injection() {
    let valid = "550e8400-e29b-41d4-a716-446655440000";
    assert_eq!(validate_mbid(valid), Some(valid.to_string()));

    let upper = "550E8400-E29B-41D4-A716-446655440000";
    assert_eq!(validate_mbid(upper), Some(valid.to_string()));

    let invalid = [
        "",
        "../550e8400-e29b-41d4-a716-446655440000",
        "550e8400-e29b-41d4-a716-446655440000?foo=bar",
        "550e8400-e29b-41d4-a716-446655440000/front",
        "550e8400e29b41d4a716446655440000",
        "{550e8400-e29b-41d4-a716-446655440000}",
        "urn:uuid:550e8400-e29b-41d4-a716-446655440000",
        "not-a-uuid-at-all",
        " 550e8400-e29b-41d4-a716-446655440000 ",
    ];
    for bad in invalid {
        assert_eq!(validate_mbid(bad), None, "mbid '{bad}' aurait dû être rejeté");
    }
}

#[test]
fn redirect_url_policy_accepts_only_allowlisted_https_hosts() {
    let allowed = [
        "https://musicbrainz.org/ws/2/release/?fmt=json",
        "https://coverartarchive.org/release/550e8400-e29b-41d4-a716-446655440000/front-500",
        "https://archive.org/download/mbid-123/front.jpg",
        "https://ia801234.us.archive.org/12/items/mbid-123/front.jpg",
        "https://COVERARTARCHIVE.ORG/release/123/front-500",
    ];
    for raw in allowed {
        let url = Url::parse(raw).expect("valid url");
        assert!(is_allowed_lookup_url(&url), "URL '{raw}' aurait dû être acceptée");
    }

    let rejected = [
        "http://coverartarchive.org/release/123/front-500",
        "http://archive.org/download/123/front.jpg",
        "https://evil.com/?archive.org",
        "https://evil.com/coverartarchive.org",
        "https://127.0.0.1/front.jpg",
        "https://[::1]/front.jpg",
        "https://user:pass@archive.org/front.jpg",
        "https://user@coverartarchive.org/front.jpg",
        "https://notarchive.org/front.jpg",
        "https://archive.org.evil.com/front.jpg",
        "https://archive.org:8443/front.jpg",
        "ftp://archive.org/front.jpg",
    ];
    for raw in rejected {
        let url = Url::parse(raw).expect("valid url");
        assert!(!is_allowed_lookup_url(&url), "URL '{raw}' aurait dû être rejetée");
    }
}

#[test]
fn bounded_payload_reader_enforces_cap_on_header_and_stream() {
    // 1. Rejet immédiat sur Content-Length > plafond
    assert!(BoundedPayloadReader::new(Some(101), 100).is_err());

    // 2. Rejet dès qu'un morceau dépasse le plafond cumulé (sans Content-Length)
    let mut reader = BoundedPayloadReader::new(None, 100).expect("init reader");
    assert!(reader.push_chunk(&[1u8; 40]).is_ok());
    assert!(reader.push_chunk(&[2u8; 40]).is_ok());
    assert!(reader.push_chunk(&[3u8; 30]).is_err()); // total = 110 > 100

    // 3. Payload sous le plafond accepté intégralement
    let mut ok_reader = BoundedPayloadReader::new(Some(11), 100).expect("init ok reader");
    ok_reader.push_chunk(b"hello ").expect("chunk 1");
    ok_reader.push_chunk(b"world").expect("chunk 2");
    assert_eq!(ok_reader.into_bytes(), b"hello world");
}

#[test]
fn network_bytes_validated_by_magic_bytes_reject_svg_and_html() {
    assert!(validate_cover_bytes(b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>".to_vec()).is_none());
    assert!(validate_cover_bytes(b"<!DOCTYPE html><html>404</html>".to_vec()).is_none());
    assert!(validate_cover_bytes(b"<?xml version=\"1.0\"?><error/>".to_vec()).is_none());

    let valid_jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F'];
    let validated = validate_cover_bytes(valid_jpeg).expect("jpeg valide");
    assert_eq!(validated.format.ext(), "jpg");
}

#[test]
fn negative_lookup_cache_blocks_immediate_retry_expires_and_stays_bounded() {
    let mut cache = NegativeLookupCache::new(3, Duration::from_secs(60));
    let t0 = Instant::now();

    assert!(!cache.is_cached_miss("k1", t0));
    cache.record_miss("k1".to_string(), t0);
    assert!(cache.is_cached_miss("k1", t0 + Duration::from_secs(10)));

    // Après expiration TTL, la clé est retirée
    assert!(!cache.is_cached_miss("k1", t0 + Duration::from_secs(61)));
    assert_eq!(cache.len(), 0);

    // Le plafond de capacité est strictement respecté (éviction de la plus ancienne entrée)
    cache.record_miss("a".to_string(), t0);
    cache.record_miss("b".to_string(), t0 + Duration::from_secs(1));
    cache.record_miss("c".to_string(), t0 + Duration::from_secs(2));
    cache.record_miss("d".to_string(), t0 + Duration::from_secs(3));
    assert_eq!(cache.len(), 3);
    assert!(!cache.is_cached_miss("a", t0 + Duration::from_secs(4)));
    assert!(cache.is_cached_miss("b", t0 + Duration::from_secs(4)));
    assert!(cache.is_cached_miss("d", t0 + Duration::from_secs(4)));
}

#[test]
fn recording_search_covers_every_reading_and_reads_the_credits() {
    let song = |artist: &str, title: &str| Song {
        artist: artist.to_string(),
        title: title.to_string(),
        album: None,
    };
    let songs = [song("A \"B\"", "C (feat. D)"), song("C", "A")];
    assert_eq!(
        recording_query(&songs).as_deref(),
        Some(
            r#"(recording:"C" AND artist:"A \"B\"") OR (recording:"A" AND artist:"C")"#
        )
    );
    assert_eq!(recording_query(&[]), None);

    let json = br#"{"count":1,"recordings":[{"id":"x","score":100,"title":"Still D.R.E.",
        "artist-credit":[{"name":"Dr. Dre","joinphrase":" feat. ","artist":{"id":"y"}},
        {"name":"Snoop Dogg"}],"releases":[{"id":"z"}]}]}"#;
    let found = parse_recordings(json).expect("réponse lisible");
    assert_eq!(found[0].title, "Still D.R.E.");
    assert_eq!(found[0].artists, ["Dr. Dre feat. Snoop Dogg", "Dr. Dre", "Snoop Dogg"]);
    assert!(parse_recordings(b"<html>").is_none());
}
