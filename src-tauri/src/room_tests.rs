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
        cover_url: None,
        blob_hash: Some("deadbeef".to_string()),
        file_ext: Some("flac".to_string()),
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

    assert!(room.enqueue_track(t1.clone()));
    assert_eq!(room.state().playback.status, PlaybackStatus::Buffering);
    assert_eq!(room.state().playback.current_track.as_ref(), Some(&t1));
    assert!(room.state().queue.is_empty());

    assert!(!room.enqueue_track(t2.clone()));
    assert_eq!(room.state().queue.len(), 1);
    assert_eq!(room.state().queue.front(), Some(&t2));
}

#[test]
fn owner_skip_bypasses_vote_and_advances_queue() {
    let mut room = setup_room_with_peers(&["alice", "bob", "charlie"]);
    let t1 = sample_track("Alice Song", "alice", AudioFormat::Flac, TrackSource::LocalFile);
    let t2 = sample_track("Bob Song", "bob", AudioFormat::Wav, TrackSource::LocalFile);
    room.enqueue_track(t1.clone());
    room.enqueue_track(t2.clone());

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
    room.enqueue_track(t1.clone());
    room.enqueue_track(t2.clone());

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
    room.enqueue_track(t1.clone());
    room.enqueue_track(t2.clone());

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
    room.enqueue_track(t1.clone());
    room.enqueue_track(t2.clone());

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
    room.enqueue_track(t1.clone());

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
    room.enqueue_track(t1.clone());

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
fn private_room_password_verification_rejects_wrong_or_missing_password() {
    let pw_hash = hash_room_password("topic-123", "secret-rodillos");
    let room = RoomManager::create_room_with_options(
        "Privé".to_string(),
        "host".to_string(),
        "Host".to_string(),
        false,
        Some(pw_hash.clone()),
    );

    assert!(room.state().requires_password);
    assert!(room.verify_peer_password(Some(&pw_hash)));
    assert!(!room.verify_peer_password(None));
    let wrong = hash_room_password("topic-123", "mauvais");
    assert!(!room.verify_peer_password(Some(&wrong)));
}
