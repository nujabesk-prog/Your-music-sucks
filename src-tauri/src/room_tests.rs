use super::*;

fn sample_track(
    title: &str,
    added_by: &str,
    format: AudioFormat,
    source: TrackSource,
) -> Track {
    Track {
        id: Uuid::new_v4(),
        title: title.to_string(),
        artist: "Test Artist".to_string(),
        duration_ms: 210_000,
        source,
        quality: AudioQuality::new(format, Some(44_100), Some(16), Some(320)),
        song: None,
        source_url: None,
        cover_url: None,
        cover_hash: None,
        cover_ext: None,
        blob_hash: Some("deadbeef".to_string()),
        file_ext: Some("flac".to_string()),
        live: None,
        added_by: added_by.to_string(),
        added_by_name: format!("User-{added_by}"),
    }
}

fn setup_room_with_peers(peer_ids: &[&str]) -> RoomManager {
    let mut room = RoomManager::create_room(
        "Salon Audiophile".to_string(),
        "host".to_string(),
        "Host".to_string(),
    );
    for id in peer_ids {
        room.upsert_peer(PeerInfo {
            id: (*id).to_string(),
            name: format!("Peer-{id}"),
            is_host: false,
        });
    }
    room
}

#[test]
fn audio_quality_never_marks_lossy_as_lossless() {
    let mp3 = AudioQuality::new(AudioFormat::Mp3, Some(44_100), None, Some(320));
    assert!(!mp3.is_lossless);
    assert_eq!(mp3.badge_label(&TrackSource::LocalFile), "MP3 320k");
    assert!(!mp3.badge_label(&TrackSource::LocalFile).contains("LOSSLESS"));

    let opus = AudioQuality::new(AudioFormat::Opus, Some(48_000), None, Some(160));
    assert!(!opus.is_lossless);
    assert_eq!(opus.badge_label(&TrackSource::YouTube), "YOUTUBE");

    let flac = AudioQuality::new(AudioFormat::Flac, Some(44_100), Some(16), None);
    assert!(flac.is_lossless);
    assert_eq!(flac.badge_label(&TrackSource::LocalFile), "LOSSLESS FLAC 44.1kHz");

    let wav = AudioQuality::new(AudioFormat::Wav, Some(96_000), Some(24), None);
    assert!(wav.is_lossless);
    assert_eq!(wav.badge_label(&TrackSource::LocalFile), "LOSSLESS WAV 96kHz");
}

#[test]
fn enqueue_activates_first_track_and_queues_subsequent() {
    let mut room = setup_room_with_peers(&["alice"]);
    let t1 = sample_track("Track 1", "host", AudioFormat::Flac, TrackSource::LocalFile);
    let t2 = sample_track("Track 2", "alice", AudioFormat::Mp3, TrackSource::LocalFile);

    assert_eq!(room.enqueue_track(t1.clone()), Ok(true));
    assert_eq!(room.state().playback.status, PlaybackStatus::Buffering);
    assert_eq!(room.state().playback.current_track.as_ref(), Some(&t1));
    assert!(room.state().queue.is_empty());

    assert_eq!(room.enqueue_track(t2.clone()), Ok(false));
    assert_eq!(room.state().queue.len(), 1);
    assert_eq!(room.state().queue.front(), Some(&t2));
}

#[test]
fn enqueue_rejects_tracks_beyond_max_queue_len() {
    let mut room = setup_room_with_peers(&["alice"]);
    let active = sample_track("Active", "host", AudioFormat::Flac, TrackSource::LocalFile);
    assert_eq!(room.enqueue_track(active), Ok(true));
    assert!(!room.is_queue_full());

    for i in 0..MAX_QUEUE_LEN {
        let track = sample_track(
            &format!("Queued-{i}"),
            "alice",
            AudioFormat::Flac,
            TrackSource::LocalFile,
        );
        assert_eq!(room.enqueue_track(track), Ok(false));
    }
    assert!(room.is_queue_full());
    assert_eq!(room.state().queue.len(), MAX_QUEUE_LEN);

    let overflow = sample_track("Overflow", "alice", AudioFormat::Flac, TrackSource::LocalFile);
    assert_eq!(
        room.enqueue_track(overflow),
        Err("La queue est pleine.")
    );
    assert_eq!(room.state().queue.len(), MAX_QUEUE_LEN);
}

#[test]
fn owner_skip_bypasses_vote_and_advances_queue() {
    let mut room = setup_room_with_peers(&["alice", "bob", "charlie"]);
    let t1 = sample_track("Alice Song", "alice", AudioFormat::Flac, TrackSource::LocalFile);
    let t2 = sample_track("Bob Song", "bob", AudioFormat::Wav, TrackSource::LocalFile);
    let _ = room.enqueue_track(t1.clone());
    let _ = room.enqueue_track(t2.clone());

    let outcome = room.request_skip(&"alice".to_string(), t1.id);
    assert_eq!(
        outcome,
        SkipOutcome::OwnerSkip {
            skipped_track: t1,
            next_track: Some(t2.clone()),
        }
    );
    assert_eq!(room.state().playback.current_track.as_ref(), Some(&t2));
    assert!(room.state().skip_votes.is_empty());
    assert_eq!(room.state().skip_vote_track_id, Some(t2.id));
}

#[test]
fn vote_skip_requires_strict_majority_including_host_and_deduplicates_votes() {
    // 4 pairs (host, alice, bob, charlie) -> quorum = (4 / 2) + 1 = 3
    let mut room = setup_room_with_peers(&["alice", "bob", "charlie"]);
    assert_eq!(room.state().skip_quorum(), 3);

    let t1 = sample_track("Host Track", "host", AudioFormat::Flac, TrackSource::LocalFile);
    let t2 = sample_track("Next Track", "alice", AudioFormat::Flac, TrackSource::LocalFile);
    let _ = room.enqueue_track(t1.clone());
    let _ = room.enqueue_track(t2.clone());

    // Vote 1 : alice -> 1/3
    assert_eq!(
        room.request_skip(&"alice".to_string(), t1.id),
        SkipOutcome::VoteRecorded {
            track_id: t1.id,
            votes: 1,
            required: 3,
        }
    );

    // Double vote d'alice refusé -> reste 1/3
    assert_eq!(
        room.request_skip(&"alice".to_string(), t1.id),
        SkipOutcome::AlreadyVoted {
            votes: 1,
            required: 3,
        }
    );

    // Vote 2 : bob -> 2/3
    assert_eq!(
        room.request_skip(&"bob".to_string(), t1.id),
        SkipOutcome::VoteRecorded {
            track_id: t1.id,
            votes: 2,
            required: 3,
        }
    );

    // Vote 3 : charlie -> 3/3 -> VotePassed
    assert_eq!(
        room.request_skip(&"charlie".to_string(), t1.id),
        SkipOutcome::VotePassed {
            votes: 3,
            required: 3,
            skipped_track: t1,
            next_track: Some(t2.clone()),
        }
    );
    assert_eq!(room.state().playback.current_track.as_ref(), Some(&t2));
    assert!(room.state().skip_votes.is_empty());
}

#[test]
fn late_vote_for_previous_track_cannot_affect_next_track() {
    let mut room = setup_room_with_peers(&["alice", "bob"]);
    let t1 = sample_track("Track 1", "host", AudioFormat::Flac, TrackSource::LocalFile);
    let t2 = sample_track("Track 2", "host", AudioFormat::Flac, TrackSource::LocalFile);
    let _ = room.enqueue_track(t1.clone());
    let _ = room.enqueue_track(t2.clone());

    // Host skippe t1 -> t2 devient actif
    let _ = room.request_skip(&"host".to_string(), t1.id);
    assert_eq!(room.state().playback.current_track.as_ref(), Some(&t2));

    // Un vote tardif pour t1 arrive de alice -> ignoré (StaleTrack)
    let late = room.request_skip(&"alice".to_string(), t1.id);
    assert_eq!(
        late,
        SkipOutcome::StaleTrack {
            expected: t2.id,
            received: t1.id,
        }
    );
    assert!(room.state().skip_votes.is_empty());
}

#[test]
fn peer_disconnect_recomputes_quorum_and_triggers_skip_immediately() {
    // 4 pairs (host, alice, bob, charlie) -> quorum = 3
    let mut room = setup_room_with_peers(&["alice", "bob", "charlie"]);
    let t1 = sample_track("Host Track", "host", AudioFormat::Flac, TrackSource::LocalFile);
    let t2 = sample_track("Next Track", "alice", AudioFormat::Flac, TrackSource::LocalFile);
    let _ = room.enqueue_track(t1.clone());
    let _ = room.enqueue_track(t2.clone());

    // alice et bob votent (2/3)
    let _ = room.request_skip(&"alice".to_string(), t1.id);
    let _ = room.request_skip(&"bob".to_string(), t1.id);

    // charlie (qui n'a pas voté) se déconnecte -> 3 pairs restants -> nouveau quorum = 2 -> skip immédiat !
    let outcome = room.handle_peer_disconnect(&"charlie".to_string());
    match outcome {
        DisconnectOutcome::PeerRemovedAndSkipped {
            peer,
            votes,
            required,
            skipped_track,
            next_track,
            ..
        } => {
            assert_eq!(peer.id, "charlie");
            assert_eq!(votes, 2);
            assert_eq!(required, 2);
            assert_eq!(skipped_track.id, t1.id);
            assert_eq!(next_track.as_ref().map(|t| t.id), Some(t2.id));
        }
        other => panic!("Attendu PeerRemovedAndSkipped, reçu: {other:?}"),
    }
    assert_eq!(room.state().playback.current_track.as_ref(), Some(&t2));
    assert!(room.state().skip_votes.is_empty());
}

#[test]
fn disconnecting_voter_removes_their_vote_and_does_not_skip() {
    // 3 pairs (host, alice, bob) -> quorum = 2
    let mut room = setup_room_with_peers(&["alice", "bob"]);
    let t1 = sample_track("Host Track", "host", AudioFormat::Flac, TrackSource::LocalFile);
    let _ = room.enqueue_track(t1.clone());

    // alice vote (1/2)
    let _ = room.request_skip(&"alice".to_string(), t1.id);

    // alice se déconnecte -> son vote est retiré (0/2 sur 2 pairs restants) -> pas de skip
    let outcome = room.handle_peer_disconnect(&"alice".to_string());
    assert!(matches!(
        outcome,
        DisconnectOutcome::PeerRemoved {
            remaining_votes: 0,
            required_votes: 2,
            ..
        }
    ));
    assert_eq!(room.state().playback.current_track.as_ref(), Some(&t1));
}

#[test]
fn ready_check_tracks_all_peers_and_cleans_up_on_disconnect() {
    let mut room = setup_room_with_peers(&["alice", "bob"]);
    let t1 = sample_track("Track 1", "host", AudioFormat::Flac, TrackSource::LocalFile);
    let _ = room.enqueue_track(t1.clone());

    assert!(room.mark_peer_ready(&"host".to_string(), t1.id));
    assert!(room.mark_peer_ready(&"alice".to_string(), t1.id));
    assert!(!room.state().all_peers_ready());

    // bob se déconnecte -> tous les pairs restants (host + alice) sont prêts
    let _ = room.handle_peer_disconnect(&"bob".to_string());
    assert!(room.state().all_peers_ready());
}

#[test]
fn gossip_message_roundtrip_serialization() {
    let track = sample_track("FLAC Demo", "host", AudioFormat::Flac, TrackSource::LocalFile);
    let msg = GossipMessage::TrackAdded { track };
    let json = serde_json::to_string(&msg).expect("serialization should succeed");
    let decoded: GossipMessage = serde_json::from_str(&json).expect("deserialization should succeed");
    assert_eq!(msg, decoded);
}

#[test]
fn host_failover_elects_lexicographically_smallest_peer_id() {
    let mut room = RoomManager::create_room(
        "Salon Failover".to_string(),
        "peer-z-host".to_string(),
        "HostZ".to_string(),
    );
    room.upsert_peer(PeerInfo {
        id: "peer-c".to_string(),
        name: "Charlie".to_string(),
        is_host: false,
    });
    room.upsert_peer(PeerInfo {
        id: "peer-a".to_string(),
        name: "Alice".to_string(),
        is_host: false,
    });
    room.upsert_peer(PeerInfo {
        id: "peer-b".to_string(),
        name: "Bob".to_string(),
        is_host: false,
    });

    // Simule la vue du pair local `peer-a`
    let mut guest_a = RoomManager::join_room("peer-a".to_string());
    guest_a.apply_state_sync(room.state().clone());
    assert!(!guest_a.state().is_host);

    // L'hôte quitte -> `peer-a` (plus petit PeerId) devient automatiquement le nouvel hôte
    let outcome = guest_a.handle_peer_disconnect(&"peer-z-host".to_string());
    match outcome {
        DisconnectOutcome::PeerRemoved { new_host, .. } => {
            let elected = new_host.expect("new host should be elected");
            assert_eq!(elected.id, "peer-a");
            assert!(elected.is_host);
        }
        other => panic!("Attendu PeerRemoved avec new_host, reçu: {other:?}"),
    }
    assert_eq!(guest_a.state().host_id, "peer-a");
    assert!(guest_a.state().is_host);
}

#[test]
fn password_hashing_uses_unique_random_salt_per_room() {
    let hash_a = hash_room_password("same-secret").expect("first hash should succeed");
    let hash_b = hash_room_password("same-secret").expect("second hash should succeed");

    assert_ne!(hash_a, hash_b);

    let salt_a = hash_a.split('$').nth(4);
    let salt_b = hash_b.split('$').nth(4);
    assert!(salt_a.is_some() && salt_b.is_some());
    assert_ne!(salt_a, salt_b);

    assert!(verify_room_password(&hash_a, "same-secret"));
    assert!(verify_room_password(&hash_b, "same-secret"));
    assert!(!verify_room_password(&hash_a, "wrong-secret"));
}

#[test]
fn state_sync_and_frontend_state_never_serialize_password_or_hash() {
    let secret = "super-secret-rodillos-42";
    let pw_hash = hash_room_password(secret).expect("argon2id hash should succeed");
    let room = RoomManager::create_room_with_options(
        "Privé".to_string(),
        "host".to_string(),
        "Host".to_string(),
        false,
        true,
    );

    let frontend_json =
        serde_json::to_string(room.state()).expect("RoomState should serialize to JSON");
    assert!(!frontend_json.contains(&pw_hash));
    assert!(!frontend_json.contains("$argon2id$"));
    assert!(!frontend_json.contains("password_hash"));
    assert!(!frontend_json.contains(secret));
    assert!(frontend_json.contains("\"requires_password\":true"));

    let sync_msg = GossipMessage::StateSync {
        state: room.state().clone(),
    };
    let sync_json = serde_json::to_string(&sync_msg).expect("StateSync should serialize to JSON");
    assert!(!sync_json.contains(&pw_hash));
    assert!(!sync_json.contains("$argon2id$"));
    assert!(!sync_json.contains("password_hash"));
    assert!(!sync_json.contains(secret));
    assert!(sync_json.contains("\"requires_password\":true"));
}

#[test]
fn enqueue_and_state_sync_sanitize_cover_urls_without_rejecting_tracks() {
    let mut host = RoomManager::create_room(
        "Salon".to_string(),
        "host".to_string(),
        "Host".to_string(),
    );

    let mut bad_track = sample_track("Malicious Cover", "host", AudioFormat::Opus, TrackSource::YouTube);
    bad_track.cover_url = Some("https://evil.com/tracker.png".to_string());
    assert_eq!(host.enqueue_track(bad_track), Ok(true));
    assert_eq!(
        host.state()
            .playback
            .current_track
            .as_ref()
            .and_then(|t| t.cover_url.as_deref()),
        None
    );

    let mut good_track = sample_track("Valid Cover", "host", AudioFormat::Opus, TrackSource::YouTube);
    good_track.cover_url = Some("https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg".to_string());
    assert_eq!(host.enqueue_track(good_track), Ok(false));
    assert_eq!(
        host.state()
            .queue
            .front()
            .and_then(|t| t.cover_url.as_deref()),
        Some("https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg")
    );

    // Simule un StateSync forgé avec des cover_url malveillantes sur current_track et queue
    let mut forged = host.state().clone();
    if let Some(cur) = forged.playback.current_track.as_mut() {
        cur.cover_url = Some("http://i.ytimg.com/vi/abc/hqdefault.jpg".to_string());
    }
    if let Some(queued) = forged.queue.front_mut() {
        queued.cover_url = Some("javascript:alert(1)".to_string());
    }

    let mut guest = RoomManager::join_room("guest".to_string());
    guest.apply_state_sync(forged);
    assert_eq!(
        guest
            .state()
            .playback
            .current_track
            .as_ref()
            .map(|t| (t.title.as_str(), t.cover_url.as_deref())),
        Some(("Malicious Cover", None))
    );
    assert_eq!(
        guest
            .state()
            .queue
            .front()
            .map(|t| (t.title.as_str(), t.cover_url.as_deref())),
        Some(("Valid Cover", None))
    );
}

#[test]
fn source_url_keeps_supported_links_and_accepts_peers_that_do_not_send_it() {
    let link = "https://www.youtube.com/watch?v=dQw4w9WgXcQ";
    let mut room = setup_room_with_peers(&["guest"]);
    for url in [link, "https://evil.com/a.exe"] {
        let mut track = sample_track("Web", "guest", AudioFormat::Aac, TrackSource::YouTube);
        track.source_url = Some(url.to_string());
        room.enqueue_track(track).expect("enqueue");
    }
    let current = room.state().playback.current_track.clone().expect("actif");
    assert_eq!(current.source_url.as_deref(), Some(link));
    assert_eq!(room.state().queue[0].source_url, None);

    // Un StateSync forgé est nettoyé de la même façon.
    let mut forged = room.state().clone();
    forged.queue[0].source_url = Some("file:///etc/passwd".to_string());
    let mut guest = RoomManager::join_room("guest".to_string());
    guest.apply_state_sync(forged);
    assert_eq!(guest.state().queue[0].source_url, None);

    // Version précédente de l'application : le champ n'existe pas.
    let mut json = serde_json::to_value(&current).expect("json");
    json.as_object_mut().expect("objet").remove("source_url");
    let old: Track = serde_json::from_value(json).expect("ancien morceau");
    assert_eq!(old.source_url, None);
}

#[test]
fn state_sync_and_track_added_carry_cover_blob_id_only_without_raw_image_data() {
    let mut host = setup_room_with_peers(&["guest"]);
    let mut track = sample_track("Local Art", "host", AudioFormat::Flac, TrackSource::LocalFile);
    let cover_hash = iroh_blobs::Hash::new(b"synthetic-cover-bytes").to_string();
    track.cover_hash = Some(cover_hash.clone());
    track.cover_ext = Some("PNG".to_string());

    assert_eq!(host.enqueue_track(track.clone()), Ok(true));
    let active = host
        .state()
        .playback
        .current_track
        .as_ref()
        .expect("active track");
    assert_eq!(active.cover_hash.as_deref(), Some(cover_hash.as_str()));
    assert_eq!(active.cover_ext.as_deref(), Some("png"));

    let sync_msg = GossipMessage::StateSync {
        state: host.state().clone(),
    };
    let sync_json = serde_json::to_string(&sync_msg).expect("serialize StateSync");
    assert!(sync_json.contains(&cover_hash));
    assert!(sync_json.contains("\"cover_ext\":\"png\""));
    assert!(!sync_json.contains("data:image/"));
    assert!(!sync_json.contains(";base64,"));
    assert!(sync_json.len() < crate::p2p_guards::MAX_GOSSIP_PAYLOAD_BYTES);

    let added_msg = GossipMessage::TrackAdded {
        track: active.clone(),
    };
    let added_json = serde_json::to_string(&added_msg).expect("serialize TrackAdded");
    assert!(added_json.contains(&cover_hash));
    assert!(!added_json.contains("data:image/"));
    assert!(added_json.len() < crate::p2p_guards::MAX_GOSSIP_PAYLOAD_BYTES);

    // Un cover_ext invalide dans un StateSync forgé est neutralisé
    let mut forged = host.state().clone();
    if let Some(cur) = forged.playback.current_track.as_mut() {
        cur.cover_ext = Some("svg".to_string());
    }
    let mut guest = RoomManager::join_room("guest".to_string());
    guest.apply_state_sync(forged);
    let guest_cur = guest
        .state()
        .playback
        .current_track
        .as_ref()
        .expect("guest track");
    assert_eq!(guest_cur.cover_hash, None);
    assert_eq!(guest_cur.cover_ext, None);
}

#[test]
fn advance_if_current_ignores_a_track_that_is_no_longer_active() {
    let mut room = setup_room_with_peers(&["alice"]);
    let t1 = sample_track("Track 1", "host", AudioFormat::Flac, TrackSource::LocalFile);
    let t2 = sample_track("Track 2", "host", AudioFormat::Flac, TrackSource::LocalFile);
    room.enqueue_track(t1.clone()).expect("enqueue t1");
    room.enqueue_track(t2.clone()).expect("enqueue t2");

    assert!(room.advance_if_current(t1.id));
    assert_eq!(room.state().playback.current_track.as_ref(), Some(&t2));
    assert!(!room.advance_if_current(t1.id), "t1 n'est plus actif");
    assert_eq!(room.state().playback.current_track.as_ref(), Some(&t2));

    assert!(room.advance_if_current(t2.id));
    assert_eq!(room.state().playback.status, PlaybackStatus::Idle);
}

#[test]
fn state_sync_keeps_local_peer_when_host_does_not_know_it_yet() {
    let host = setup_room_with_peers(&[]);
    let mut guest = RoomManager::join_room("alice".to_string());
    guest.upsert_peer(PeerInfo {
        id: "alice".to_string(),
        name: "Alice".to_string(),
        is_host: false,
    });
    guest.apply_state_sync(host.state().clone());
    assert_eq!(guest.state().peers["alice"].name, "Alice");
    assert!(guest.state().peers.contains_key("host"));
}

#[test]
fn track_texts_are_bounded_and_stripped_of_control_chars() {
    let mut room = setup_room_with_peers(&[]);
    let mut track = sample_track("x", "host", AudioFormat::Flac, TrackSource::LocalFile);
    track.title = format!("a\u{0}b{}", "é".repeat(5_000));
    room.enqueue_track(track).expect("enqueue");
    let title = &room
        .state()
        .playback
        .current_track
        .as_ref()
        .expect("track")
        .title;
    assert_eq!(title.chars().count(), MAX_TRACK_TEXT_CHARS);
    assert!(title.starts_with("abé"));
}

fn queue_titles(room: &RoomManager) -> Vec<&str> {
    room.state().queue.iter().map(|t| t.title.as_str()).collect()
}

/// Ajoute des morceaux nommés d'après leur auteur : `a1` vient du membre `a`.
fn enqueue_titles(room: &mut RoomManager, titles: &[&str]) {
    for title in titles {
        let owner = if title.starts_with('h') { "host" } else { &title[..1] };
        let track = sample_track(title, owner, AudioFormat::Flac, TrackSource::LocalFile);
        room.enqueue_track(track).expect("enqueue");
    }
}

fn queued_id(room: &RoomManager, title: &str) -> TrackId {
    let track = room.state().queue.iter().find(|t| t.title == title);
    track.expect("queued track").id
}

fn move_track(room: &RoomManager, title: &str, earlier: bool) -> QueueEdit {
    let track_id = queued_id(room, title);
    QueueEdit::Move { track_id, earlier }
}

fn remove_track(room: &RoomManager, title: &str) -> QueueEdit {
    let track_id = queued_id(room, title);
    QueueEdit::Remove { track_id }
}

#[test]
fn turns_follow_entry_order_whatever_the_order_of_additions() {
    // `z` est entré avant `a` : l'ordre d'entrée compte, pas celui des identifiants.
    let mut room = setup_room_with_peers(&["z", "a"]);
    assert_eq!(room.state().queue_mode, QueueMode::TakeTurns);
    enqueue_titles(&mut room, &["z1", "z2", "z3", "z4", "z5", "a1", "h1", "a2"]);
    assert_eq!(queue_titles(&room), ["a1", "h1", "z2", "a2", "z3", "z4", "z5"]);

    // Le tour continue après le morceau en cours, y compris pour un ajout tardif.
    room.advance_track();
    enqueue_titles(&mut room, &["h2", "a3"]);
    assert_eq!(
        queue_titles(&room),
        ["h1", "z2", "a2", "h2", "z3", "a3", "z4", "z5"]
    );
}

#[test]
fn departed_member_keeps_their_turn_until_their_tracks_are_played() {
    let mut room = setup_room_with_peers(&["z", "a"]);
    enqueue_titles(&mut room, &["h1", "z1", "z2", "a1", "a2"]);
    room.handle_peer_disconnect(&"z".to_string());
    assert_eq!(queue_titles(&room), ["z1", "a1", "z2", "a2"]);
    assert_eq!(room.state().turn_order, ["host", "z", "a"]);

    let edit = remove_track(&room, "z1");
    assert!(room.edit_queue(&"host".to_string(), edit));
    let edit = remove_track(&room, "z2");
    assert!(room.edit_queue(&"host".to_string(), edit));
    assert_eq!(room.state().turn_order, ["host", "a"]);
    assert_eq!(queue_titles(&room), ["a1", "a2"]);
}

#[test]
fn free_mode_keeps_displayed_order_then_appends() {
    let mut room = setup_room_with_peers(&["a"]);
    enqueue_titles(&mut room, &["a1", "a2", "a3", "h1"]);
    assert_eq!(queue_titles(&room), ["h1", "a2", "a3"]);
    room.set_queue_mode(QueueMode::Free);
    enqueue_titles(&mut room, &["a4", "h2"]);
    assert_eq!(queue_titles(&room), ["h1", "a2", "a3", "a4", "h2"]);
    room.set_queue_mode(QueueMode::TakeTurns);
    assert_eq!(queue_titles(&room), ["h1", "a2", "h2", "a3", "a4"]);
}

#[test]
fn queue_edits_are_limited_to_own_tracks_except_for_the_host() {
    let (host, a) = ("host".to_string(), "a".to_string());
    let mut room = setup_room_with_peers(&["a", "b"]);
    enqueue_titles(&mut room, &["h1", "a1", "b1", "a2", "b2"]);
    assert_eq!(queue_titles(&room), ["a1", "b1", "a2", "b2"]);

    // Un membre ne touche ni aux morceaux des autres, ni au salon s'il n'en fait pas partie.
    let refused = [remove_track(&room, "b1"), move_track(&room, "b2", true)];
    for edit in refused {
        assert!(!room.edit_queue(&a, edit));
    }
    let edit = remove_track(&room, "a1");
    assert!(!room.edit_queue(&"intrus".to_string(), edit));

    // Il échange les siens entre eux : ceux de `b` gardent leur rang.
    let edit = move_track(&room, "a2", true);
    assert!(room.edit_queue(&a, edit));
    assert_eq!(queue_titles(&room), ["a2", "b1", "a1", "b2"]);
    assert!(!room.edit_queue(&a, edit), "déjà le premier des siens");

    // L'hôte ne casse pas le tour de rôle, mais déplace tout en mode libre.
    let edit = move_track(&room, "b2", true);
    assert!(!room.edit_queue(&host, edit));
    room.set_queue_mode(QueueMode::Free);
    assert!(room.edit_queue(&host, edit));
    assert_eq!(queue_titles(&room), ["a2", "b1", "b2", "a1"]);

    let edit = remove_track(&room, "b1");
    assert!(room.edit_queue(&host, edit));
    assert!(!room.edit_queue(&host, edit), "morceau déjà retiré");
    assert_eq!(queue_titles(&room), ["a2", "b2", "a1"]);
}

#[test]
fn new_host_inherits_queue_mode_turns_and_rights() {
    let mut room = setup_room_with_peers(&["z", "a"]);
    enqueue_titles(&mut room, &["h1", "a1", "a2", "z1"]);

    let mut guest = RoomManager::join_room("a".to_string());
    guest.apply_state_sync(room.state().clone());
    guest.handle_peer_disconnect(&"host".to_string());
    assert!(guest.state().is_host);
    assert_eq!(guest.state().queue_mode, QueueMode::TakeTurns);
    assert_eq!(queue_titles(&guest), ["z1", "a1", "a2"]);
    enqueue_titles(&mut guest, &["z2"]);
    assert_eq!(queue_titles(&guest), ["z1", "a1", "z2", "a2"]);
    let edit = remove_track(&guest, "z1");
    assert!(guest.edit_queue(&"a".to_string(), edit));
}

#[test]
fn state_from_an_older_host_is_read_as_free_mode() {
    let room = setup_room_with_peers(&["a"]);
    let mut json = serde_json::to_value(room.state()).expect("serialize");
    let fields = json.as_object_mut().expect("object");
    fields.remove("queue_mode");
    fields.remove("turn_order");
    let state: RoomState = serde_json::from_value(json).expect("deserialize");
    assert_eq!(state.queue_mode, QueueMode::Free);
    assert!(state.turn_order.is_empty());
}

#[test]
fn queue_edit_survives_gossip_and_matches_the_interface_format() {
    let track_id = Uuid::new_v4();
    let edit = QueueEdit::Move { track_id, earlier: true };
    assert_eq!(
        serde_json::to_value(edit).expect("serialize"),
        serde_json::json!({ "kind": "move", "track_id": track_id, "earlier": true })
    );
    let message = GossipMessage::QueueEdit { requester_id: "a".to_string(), edit };
    let bytes = serde_json::to_vec(&message).expect("serialize");
    assert_eq!(serde_json::from_slice::<GossipMessage>(&bytes).expect("decode"), message);
}

#[test]
fn download_progress_is_kept_until_the_member_is_ready_or_leaves() {
    let mut room = setup_room_with_peers(&["a", "b"]);
    let (a, b) = ("a".to_string(), "b".to_string());
    let track = sample_track("T", "host", AudioFormat::Mp3, TrackSource::LocalFile);
    let id = track.id;
    room.enqueue_track(track).expect("enqueue");
    let half = DownloadProgress {
        received_bytes: 50,
        total_bytes: 100,
    };

    assert!(room.note_download(&a, id, half));
    assert!(!room.note_download(&a, id, half), "rien de nouveau");
    assert!(!room.note_download(&a, Uuid::new_v4(), half), "autre morceau");
    assert!(!room.note_download(&"inconnu".to_string(), id, half));
    assert!(room.note_download(&b, id, half));

    room.mark_peer_ready(&a, id);
    assert!(!room.note_download(&a, id, half), "message arrivé en retard");
    room.handle_peer_disconnect(&b);
    assert!(room.state().playback.downloads.is_empty());
}

#[test]
fn state_of_an_older_host_has_no_downloads() {
    let mut json = serde_json::to_value(setup_room_with_peers(&["a"]).state()).expect("json");
    json["playback"].as_object_mut().expect("objet").remove("downloads");
    let state: RoomState = serde_json::from_value(json).expect("état 0.2.0");
    assert!(state.playback.downloads.is_empty());
}

#[test]
fn a_live_takes_its_turn_like_any_track_and_ends_by_its_performer() {
    let mut room = setup_room_with_peers(&["alice", "bob"]);
    for (title, by) in [("h1", "host"), ("a1", "alice"), ("a2", "alice")] {
        let track = sample_track(title, by, AudioFormat::Flac, TrackSource::LocalFile);
        room.enqueue_track(track).expect("ajout");
    }
    let live = Track::new_live("bob".to_string(), "Bob".to_string(), 20);
    let live_id = live.id;
    assert_eq!(live.badge_label(), "LIVE");
    assert_eq!(room.enqueue_track(live), Ok(false));
    let order: Vec<_> = room.state().queue.iter().map(|t| t.title.as_str()).collect();
    assert_eq!(order, ["a1", "Live", "a2"]);

    room.advance_track();
    room.advance_track();
    assert_eq!(room.state().playback.current_live().map(|t| t.id), Some(live_id));
    assert!(room.start_playback(live_id, 20_000, 0));
    assert!(!room.pause(5_000), "un direct ne se met pas en pause");
    assert!(!room.resume(5_000, 1_000));
    assert_eq!(room.state().playback.host_start_at_ms, Some(20_000));

    assert!(matches!(
        room.request_skip(&"alice".to_string(), live_id),
        SkipOutcome::VoteRecorded { .. }
    ));
    let outcome = room.request_skip(&"bob".to_string(), live_id);
    assert!(matches!(outcome, SkipOutcome::OwnerSkip { .. }));
    assert_eq!(room.state().playback.current_track.as_ref().map(|t| t.title.as_str()), Some("a2"));
}

#[test]
fn a_live_from_a_peer_is_bounded_and_older_versions_can_read_it() {
    let mut forged = Track::new_live("bob".to_string(), "Bob".to_string(), u16::MAX);
    forged.blob_hash = Some("deadbeef".to_string());
    forged.duration_ms = 1;
    let mut guest = RoomManager::join_room("me".to_string());
    let mut remote = setup_room_with_peers(&["bob", "me"]).state().clone();
    remote.playback.current_track = Some(forged.clone());
    remote.queue.push_back(forged.clone());
    guest.apply_state_sync(remote);
    let state = guest.state();
    for track in state.playback.current_track.iter().chain(&state.queue) {
        assert_eq!(track.live, Some(Live { delay_secs: MAX_LIVE_DELAY_SECS }));
        assert_eq!((track.blob_hash.as_ref(), track.duration_ms), (None, 0));
    }

    // Un morceau ordinaire s'écrit comme avant, et se relit sans le nouveau champ.
    let track = sample_track("t", "bob", AudioFormat::Flac, TrackSource::LocalFile);
    let json = serde_json::to_string(&track).expect("json");
    assert!(!json.contains("live"));
    assert_eq!(serde_json::from_str::<Track>(&json).expect("lecture"), track);
}
