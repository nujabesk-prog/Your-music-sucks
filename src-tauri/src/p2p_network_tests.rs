//! Tests réseau avec de vrais nœuds Iroh sur la machine locale (sans relais ni DNS).

use std::time::Duration;

use iroh::address_lookup::memory::MemoryLookup;
use iroh_gossip::Event;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::time::timeout;

use super::*;
use crate::p2p_guards::decode_gossip_payload;
use crate::room::{
    AudioFormat, AudioQuality, MAX_QUEUE_LEN, RoomManager, Track, TrackSource, hash_room_password,
};

const WAIT: Duration = Duration::from_secs(15);

/// Annuaire local : garde ce qu'on y dépose (PUT) et le rend tel quel (GET).
fn spawn_directory() -> Url {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    listener.set_nonblocking(true).expect("nonblocking");
    let url = format!("http://{}/pkarr", listener.local_addr().expect("addr"));
    let listener = tokio::net::TcpListener::from_std(listener).expect("listener");
    tokio::spawn(async move {
        let records = Arc::new(Mutex::new(HashMap::<String, Vec<u8>>::new()));
        while let Ok((mut stream, _)) = listener.accept().await {
            let records = Arc::clone(&records);
            tokio::spawn(async move {
                let mut request = Vec::new();
                let (head, body_start) = loop {
                    if stream.read_buf(&mut request).await.expect("lecture") == 0 {
                        return;
                    }
                    if let Some(end) = request.windows(4).position(|w| w == b"\r\n\r\n") {
                        break (String::from_utf8_lossy(&request[..end]).into_owned(), end + 4);
                    }
                };
                let path = head.split(' ').nth(1).expect("chemin").to_string();
                let (status, body) = if head.starts_with("PUT") {
                    let length: usize = head
                        .lines()
                        .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length: ")?.parse().ok())
                        .expect("content-length");
                    while request.len() < body_start + length {
                        stream.read_buf(&mut request).await.expect("lecture");
                    }
                    let record = request[body_start..].to_vec();
                    records.lock().expect("fiches").insert(path, record);
                    ("204 No Content", Vec::new())
                } else {
                    match records.lock().expect("fiches").get(&path) {
                        Some(record) => ("200 OK", record.clone()),
                        None => ("404 Not Found", Vec::new()),
                    }
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes()).await;
                let _ = stream.write_all(&body).await;
            });
        }
    });
    url.parse().expect("url")
}

struct TestNet {
    directory: Url,
    lookup: MemoryLookup,
    root: PathBuf,
}

impl TestNet {
    fn new() -> Self {
        Self {
            directory: spawn_directory(),
            lookup: MemoryLookup::new(),
            root: std::env::temp_dir().join(format!("rodillos-net-{}", Uuid::new_v4())),
        }
    }

    fn manager(&self) -> P2pManager {
        P2pManager {
            directory: self.directory.clone(),
            ..P2pManager::default()
        }
    }

    async fn endpoint(&self, secret_key: SecretKey) -> Endpoint {
        let endpoint = Endpoint::builder(presets::Minimal)
            .secret_key(secret_key)
            .relay_mode(RelayMode::Disabled)
            .address_lookup(self.lookup.clone())
            .bind()
            .await
            .expect("bind");
        self.lookup.set_endpoint_info(endpoint.addr());
        endpoint
    }

    async fn host(&self, room: RoomManager, password: Option<&str>) -> TestHost {
        let hash = password.map(|p| hash_room_password(p).expect("hash"));
        self.host_as(SecretKey::generate(), None, room, hash).await
    }

    async fn host_as(
        &self,
        secret_key: SecretKey,
        room_id: Option<TopicId>,
        room: RoomManager,
        password_hash: Option<String>,
    ) -> TestHost {
        let endpoint = self.endpoint(secret_key).await;
        let state = room.state().clone();
        let mut manager = self.manager();
        let options = HostOptions {
            room_id,
            room_name: "Salon".to_string(),
            is_public: false,
            password_hash,
            snapshot: Arc::new(move || {
                let state = state.clone();
                Box::pin(async move { state })
            }),
        };
        let HostedRoom {
            code,
            ticket,
            receiver,
            ..
        } = manager
            .host_on(endpoint, false, options, &self.root)
            .await
            .expect("host");
        TestHost {
            manager,
            code: code.to_string(),
            ticket,
            receiver,
        }
    }

    async fn join(&self, ticket: &str, password: Option<&str>) -> (P2pManager, Result<JoinedRoom>) {
        let endpoint = self.endpoint(SecretKey::generate()).await;
        let mut manager = self.manager();
        let invite = RoomInvite::parse(ticket).expect("ticket");
        let joined = manager
            .join_on(
                endpoint,
                invite,
                false,
                password.map(str::to_string),
                &self.root,
            )
            .await;
        (manager, joined)
    }
}

impl Drop for TestNet {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

struct TestHost {
    manager: P2pManager,
    code: String,
    ticket: String,
    receiver: GossipReceiver,
}

fn room_with_tracks(count: usize) -> RoomManager {
    let mut room = RoomManager::create_room("Salon".into(), "host".into(), "Hôte".into());
    for i in 0..count {
        room.enqueue_track(Track {
            id: Uuid::new_v4(),
            title: format!("{i} {}", "é".repeat(300)),
            artist: "a".repeat(300),
            duration_ms: 240_000,
            source: TrackSource::LocalFile,
            quality: AudioQuality::new(AudioFormat::Flac, Some(44_100), Some(16), Some(900)),
            song: Some(crate::song_names::Song {
                artist: "é".repeat(300),
                title: "é".repeat(300),
                album: Some("é".repeat(300)),
            }),
            source_url: Some(format!("https://youtu.be/{}", "d".repeat(500))),
            cover_url: None,
            cover_hash: Some("a".repeat(64)),
            cover_ext: Some("jpg".into()),
            blob_hash: Some("b".repeat(64)),
            file_ext: Some("flac".into()),
            live: None,
            added_by: "c".repeat(64),
            added_by_name: "Jules".into(),
        })
        .expect("enqueue");
    }
    room
}

async fn next_message(receiver: &mut GossipReceiver) -> GossipMessage {
    timeout(WAIT, async {
        loop {
            match receiver.next().await.expect("flux fermé").expect("gossip") {
                Event::Received(msg) => {
                    return decode_gossip_payload(&msg.content).expect("décodage");
                }
                _ => continue,
            }
        }
    })
    .await
    .expect("aucun message reçu")
}

#[tokio::test(flavor = "multi_thread")]
async fn password_is_checked_before_entry_and_ticket_never_reveals_the_topic() {
    let net = TestNet::new();
    let host = net.host(room_with_tracks(1), Some("s3cret")).await;

    let ticket = RoomTicket::decode(&host.ticket).expect("ticket");
    assert!(ticket.requires_password);
    assert_ne!(Some(ticket.topic_id()), host.manager.topic_id());

    let (missing_manager, missing) = net.join(&host.ticket, None).await;
    let err = missing.err().expect("refus sans mot de passe").to_string();
    assert_eq!(err, "Ce salon est protégé par un mot de passe.");
    assert!(!missing_manager.is_active());

    let (wrong_manager, wrong) = net.join(&host.ticket, Some("mauvais")).await;
    let err = wrong
        .err()
        .expect("refus du mauvais mot de passe")
        .to_string();
    assert_eq!(err, "Mot de passe incorrect.");
    assert!(!wrong_manager.is_active());

    let (guest, joined) = net.join(&host.ticket, Some("s3cret")).await;
    let joined = joined.expect("entrée acceptée");
    assert_eq!(guest.topic_id(), host.manager.topic_id());
    assert_eq!(joined.state.room_name, "Salon");
    assert!(joined.state.playback.current_track.is_some());
}

/// Le ticket d'un salon n'ouvre pas le salon suivant du même hôte, même sans mot de passe.
#[tokio::test(flavor = "multi_thread")]
async fn a_ticket_only_opens_its_own_room() {
    let net = TestNet::new();
    let key = SecretKey::generate();
    let mut old = net
        .host_as(key.clone(), None, room_with_tracks(0), None)
        .await;
    let old_room = old.manager.room_id();
    old.manager.shutdown().await;

    let mut other = net
        .host_as(key.clone(), None, room_with_tracks(0), None)
        .await;
    let err = net.join(&old.ticket, None).await.1.err().expect("refus");
    assert_eq!(err.to_string(), "Ce ticket est celui d'un autre salon de cet hôte.");
    net.join(&other.ticket, None).await.1.expect("bon ticket");

    // Un invité en 0.2.0 ne dit pas quel salon il demande.
    let guest = net.endpoint(SecretKey::generate()).await;
    let host_id = key.public();
    let err = request_join(&guest, host_id, None, None).await.err().expect("refus");
    assert_eq!(err.to_string(), "Mettez l'app à jour pour entrer dans ce salon.");
    other.manager.shutdown().await;

    let hash = Some(hash_room_password("s3cret").expect("hash"));
    let mut protected = net.host_as(key.clone(), None, room_with_tracks(0), hash).await;
    request_join(&guest, host_id, None, Some("s3cret".into()))
        .await
        .expect("0.2.0 avec le mot de passe");
    protected.manager.shutdown().await;

    // Salon d'origine rouvert : les tickets déjà partagés marchent de nouveau.
    let reopened = net.host_as(key, old_room, room_with_tracks(0), None).await;
    assert_eq!(reopened.code, old.code);
    net.join(&old.ticket, None).await.1.expect("ancien ticket");
    net.join(&old.code, None).await.1.expect("ancien ticket court");
}

/// Le ticket court mène au même salon, et le mot de passe reste vérifié par l'hôte.
#[tokio::test(flavor = "multi_thread")]
async fn short_code_opens_the_room_and_keeps_the_password() {
    let net = TestNet::new();
    let host = net.host(room_with_tracks(1), Some("s3cret")).await;
    assert_eq!(host.code.len(), 11);

    let (_, refused) = net.join(&host.code, None).await;
    let err = refused.err().expect("refus sans mot de passe").to_string();
    assert_eq!(err, "Ce salon est protégé par un mot de passe.");

    let typed = host.code.to_lowercase().replace('-', " ");
    let (guest, joined) = net.join(&typed, Some("s3cret")).await;
    let joined = joined.expect("entrée acceptée");
    assert_eq!(guest.topic_id(), host.manager.topic_id());
    assert_eq!(guest.room_id(), host.manager.room_id());
    // Le ticket complet reconstitué sert à revenir depuis le carnet, sans l'annuaire.
    let full = joined.ticket.encode().expect("ticket");
    assert_eq!(joined.ticket.room_name, "Salon");
    let (_, again) = net.join(&full, Some("s3cret")).await;
    again.expect("retour avec le ticket complet");

    let err = net.join("00000-00000", None).await.1.err().expect("inconnu");
    assert!(err.to_string().starts_with("Salon introuvable"), "{err}");
}

/// Qui connaît le ticket peut remplacer la fiche, mais pas attirer les invités chez soi.
#[tokio::test(flavor = "multi_thread")]
async fn someone_with_the_code_cannot_impersonate_the_host() {
    let net = TestNet::new();
    let host = net.host(room_with_tracks(0), Some("s3cret")).await;
    let code = RoomCode::parse(&host.code).expect("code");
    let room_id = host.manager.room_id().expect("salon");

    let guest = net.endpoint(SecretKey::generate()).await;
    let host_id = host.manager.host_endpoint_id().expect("hôte");
    let found = code.resolve(&guest, &net.directory).await.expect("fiche");
    assert_eq!(found, (host_id, room_id));

    let intruder = net.endpoint(SecretKey::generate()).await;
    let _forged = code
        .publish(&intruder, &net.directory, room_id)
        .await
        .expect("fausse fiche");
    let err = timeout(WAIT, async {
        loop {
            if let Err(err) = code.resolve(&guest, &net.directory).await {
                return err.to_string();
            }
        }
    })
    .await
    .expect("la fausse fiche doit être refusée");
    assert_eq!(err, "Ticket de salon invalide.");
}

/// Un salon rouvert garde son ticket et son mot de passe, mais change de topic secret.
#[tokio::test(flavor = "multi_thread")]
async fn reopened_room_keeps_its_ticket_and_password() {
    let net = TestNet::new();
    let key = SecretKey::generate();
    let hash = Some(hash_room_password("s3cret").expect("hash"));

    let mut first = net
        .host_as(key.clone(), None, room_with_tracks(0), hash.clone())
        .await;
    let first_topic = first.manager.topic_id();
    let room_id = first.manager.room_id();
    first.manager.shutdown().await;

    let reopened = net.host_as(key, room_id, room_with_tracks(0), hash).await;
    assert_eq!(reopened.ticket, first.ticket);
    assert_eq!(reopened.code, first.code);
    assert_ne!(reopened.manager.topic_id(), first_topic);

    let (_, refused) = net.join(&first.ticket, None).await;
    assert!(refused.is_err());
    let (guest, joined) = net.join(&first.ticket, Some("s3cret")).await;
    joined.expect("entrée acceptée");
    assert_eq!(guest.topic_id(), reopened.manager.topic_id());
}

#[tokio::test(flavor = "multi_thread")]
async fn intruder_with_only_the_ticket_hears_nothing() {
    let net = TestNet::new();
    let mut host = net.host(room_with_tracks(0), Some("s3cret")).await;
    let (guest, joined) = net.join(&host.ticket, Some("s3cret")).await;
    let mut guest_rx = joined.expect("entrée").receiver;
    timeout(WAIT, guest_rx.joined())
        .await
        .expect("délai")
        .expect("connecté");

    // L'intrus utilise tout ce que le ticket contient, sans passer par la porte d'entrée.
    let ticket = RoomTicket::decode(&host.ticket).expect("ticket");
    let endpoint = net.endpoint(SecretKey::generate()).await;
    let gossip = Gossip::builder()
        .max_message_size(MAX_GOSSIP_PAYLOAD_BYTES)
        .spawn(endpoint.clone());
    let _router = Router::builder(endpoint)
        .accept(iroh_gossip::ALPN, gossip.clone())
        .spawn();
    let mut intruder = gossip
        .subscribe(
            ticket.topic_id(),
            vec![ticket.host_endpoint_id().expect("hôte")],
        )
        .await
        .expect("souscription");
    let listen = tokio::spawn(async move {
        timeout(Duration::from_secs(4), async {
            while let Some(event) = intruder.next().await {
                if matches!(event, Ok(Event::Received(_) | Event::NeighborUp(_))) {
                    return;
                }
            }
            std::future::pending::<()>().await;
        })
        .await
        .is_err()
    });

    for i in 0..10 {
        let hello = GossipMessage::PeerGoodbye {
            peer_id: format!("message-{i}"),
        };
        guest.broadcast(&hello).await.expect("envoi");
        assert_eq!(next_message(&mut host.receiver).await, hello);
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert!(
        listen.await.expect("écoute"),
        "l'intrus a reçu quelque chose"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn repeated_wrong_passwords_are_locked_out_for_that_peer() {
    let net = TestNet::new();
    let host = net.host(room_with_tracks(0), Some("s3cret")).await;
    let host_id = host.manager.local_endpoint_id().expect("id");
    let endpoint = net.endpoint(SecretKey::generate()).await;
    for _ in 0..5 {
        let err = request_join(&endpoint, host_id, None, Some("non".into())).await;
        assert_eq!(
            err.expect_err("refus").to_string(),
            "Mot de passe incorrect."
        );
    }
    let err = request_join(&endpoint, host_id, None, Some("s3cret".into())).await;
    assert!(
        err.expect_err("bloqué")
            .to_string()
            .starts_with("Trop d'essais")
    );
    // Un autre invité n'est pas pénalisé.
    let other = net.endpoint(SecretKey::generate()).await;
    assert!(
        request_join(&other, host_id, None, Some("s3cret".into()))
            .await
            .is_ok()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn full_queue_state_reaches_guest_at_entry_and_by_gossip() {
    let net = TestNet::new();
    let room = room_with_tracks(MAX_QUEUE_LEN + 1);
    let state = room.state().clone();
    let host = net.host(room, None).await;
    let (_guest, joined) = net.join(&host.ticket, None).await;
    let mut joined = joined.expect("entrée");
    assert_eq!(joined.state.queue.len(), MAX_QUEUE_LEN);

    timeout(WAIT, joined.receiver.joined())
        .await
        .expect("délai")
        .expect("connecté");
    let sync = GossipMessage::StateSync { state };
    host.manager
        .broadcast(&sync)
        .await
        .expect("envoi de l'état complet");
    assert_eq!(next_message(&mut joined.receiver).await, sync);
}

#[tokio::test(flavor = "multi_thread")]
async fn download_does_not_hold_the_network_lock() {
    let net = TestNet::new();
    let host = net.host(room_with_tracks(0), None).await;
    let (guest, joined) = net.join(&host.ticket, None).await;
    joined.expect("entrée");

    let source = net.root.join("source.wav");
    let content = wav_bytes(3_000_000);
    std::fs::write(&source, &content).expect("écriture");
    let hash = host
        .manager
        .transfers()
        .expect("session")
        .share_file(&source)
        .await
        .expect("partage");

    let host_id = guest.host_endpoint_id().expect("hôte");
    let guest = tokio::sync::Mutex::new(guest);
    let transfers = guest.lock().await.transfers().expect("session");
    let cache = net.root.join("cache");
    let download =
        transfers.download_blob_to_file(&hash, vec![host_id], &cache, Uuid::new_v4(), Some("wav"), None);
    let (path, sent) = tokio::join!(download, async {
        // Un verrou exclusif reste disponible pendant le transfert.
        timeout(Duration::from_millis(500), guest.lock())
            .await
            .is_ok()
    });
    assert!(sent);
    let copy = std::fs::read(path.expect("téléchargement")).expect("lecture");
    assert_eq!(copy, content);
}

/// Le fichier n'est pas disponible au premier essai : le transfert reprend tout seul.
#[tokio::test(flavor = "multi_thread")]
async fn interrupted_download_is_retried_and_reports_its_progress() {
    let net = TestNet::new();
    let host = net.host(room_with_tracks(0), None).await;
    let (guest, joined) = net.join(&host.ticket, None).await;
    joined.expect("entrée");
    let source = net.root.join("source.wav");
    let content = wav_bytes(3_000_000);
    std::fs::write(&source, &content).expect("écriture");
    let hash = Hash::new(&content).to_string();

    let (progress, received) = tokio::sync::watch::channel(crate::room::DownloadProgress::default());
    let provider = vec![guest.host_endpoint_id().expect("hôte")];
    let transfers = guest.transfers().expect("session");
    let cache = net.root.join("cache");
    let sharer = host.manager.transfers().expect("session");
    let (path, shared) = tokio::join!(
        transfers.download_blob_to_file(
            &hash,
            provider,
            &cache,
            Uuid::new_v4(),
            Some("wav"),
            Some(&progress),
        ),
        async {
            tokio::time::sleep(Duration::from_millis(300)).await;
            sharer.share_file(&source).await
        }
    );
    assert_eq!(shared.expect("partage"), hash);
    assert_eq!(std::fs::read(path.expect("reprise")).expect("lecture"), content);
    let last = *received.borrow();
    assert_eq!(last.total_bytes, content.len() as u64);
    assert!(last.received_bytes > 0);
}

/// WAV PCM 16 bits stéréo de `data_len` octets.
fn wav_bytes(data_len: u32) -> Vec<u8> {
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + data_len).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16_u32.to_le_bytes());
    wav.extend([1, 0, 2, 0]);
    wav.extend(44_100_u32.to_le_bytes());
    wav.extend(176_400_u32.to_le_bytes());
    wav.extend([4, 0, 16, 0]);
    wav.extend(b"data");
    wav.extend(data_len.to_le_bytes());
    wav.extend((0..data_len).map(|i| (i % 7) as u8));
    wav
}

/// Vrai si un fichier du dossier (sous-dossiers compris) contient `needle`.
fn dir_contains(dir: &Path, needle: &[u8]) -> bool {
    std::fs::read_dir(dir).is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            let path = entry.path();
            if path.is_dir() {
                return dir_contains(&path, needle);
            }
            std::fs::read(&path)
                .is_ok_and(|bytes| bytes.windows(needle.len()).any(|w| w == needle))
        })
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn received_file_that_is_not_audio_is_refused_and_erased() {
    let net = TestNet::new();
    let host = net.host(room_with_tracks(0), None).await;
    let (guest, joined) = net.join(&host.ticket, None).await;
    joined.expect("entrée");
    let provider = vec![guest.host_endpoint_id().expect("hôte")];
    let sharer = host.manager.transfers().expect("session");
    let transfers = guest.transfers().expect("session");
    let guest_store = guest.session.as_ref().expect("session").store_dir.clone();
    let cache = net.root.join("cache");

    // Un vrai morceau, et un programme renommé par une application modifiée.
    let song = net.root.join("song.wav");
    std::fs::write(&song, wav_bytes(400_000)).expect("écriture");
    let song_hash = sharer.share_file(&song).await.expect("partage");
    let marker = b"PROGRAMME-DEGUISE";
    let fake = net.root.join("fake.mp3");
    std::fs::write(&fake, marker.repeat(20_000)).expect("écriture");
    let fake_hash = sharer.share_file(&fake).await.expect("partage");

    let song_path = transfers
        .download_blob_to_file(&song_hash, provider.clone(), &cache, Uuid::new_v4(), Some("wav"), None)
        .await
        .expect("vrai morceau accepté");
    // Refusé au premier essai, puis sans nouveau téléchargement.
    for _ in 0..2 {
        let err = transfers
            .download_blob_to_file(&fake_hash, provider.clone(), &cache, Uuid::new_v4(), Some("mp3"), None)
            .await
            .expect_err("faux morceau refusé");
        assert_eq!(err.to_string(), NOT_AUDIO_ERROR);
    }
    let cached: Vec<_> = std::fs::read_dir(&cache).expect("cache").flatten().collect();
    assert_eq!(cached.len(), 1);
    assert_eq!(cached[0].path(), song_path);

    // Le stockage de session de l'invité est nettoyé, sans perdre le vrai morceau.
    timeout(WAIT, async {
        while dir_contains(&guest_store, marker) {
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
    .await
    .expect("copie de session effacée");
    let status = async |hash: &str| {
        let hash = Hash::from_str(hash).expect("hash");
        transfers.store.blobs().status(hash).await.expect("statut")
    };
    assert!(matches!(status(&song_hash).await, BlobStatus::Complete { .. }));
    assert!(matches!(status(&fake_hash).await, BlobStatus::NotFound));
}

#[tokio::test(flavor = "multi_thread")]
async fn released_tracks_are_erased_from_both_session_stores() {
    let net = TestNet::new();
    let host = net.host(room_with_tracks(0), None).await;
    let (guest, joined) = net.join(&host.ticket, None).await;
    joined.expect("entrée");
    let provider = vec![guest.host_endpoint_id().expect("hôte")];
    let sharer = host.manager.transfers().expect("session");
    let receiver = guest.transfers().expect("session");

    let mut hashes = Vec::new();
    for (name, len) in [("old.wav", 400_000), ("current.wav", 300_000)] {
        let song = net.root.join(name);
        std::fs::write(&song, wav_bytes(len)).expect("écriture");
        let hash = sharer.share_file(&song).await.expect("partage");
        receiver
            .download_blob_to_file(
                &hash,
                provider.clone(),
                &net.root.join("cache"),
                Uuid::new_v4(),
                Some("wav"),
                None,
            )
            .await
            .expect("téléchargement");
        hashes.push(Hash::from_str(&hash).expect("hash"));
    }

    for transfers in [&sharer, &receiver] {
        transfers.release(&hashes[0].to_string());
        let status = async |hash| transfers.store.blobs().status(hash).await.expect("statut");
        timeout(WAIT, async {
            while !matches!(status(hashes[0]).await, BlobStatus::NotFound) {
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        })
        .await
        .expect("ancien morceau effacé");
        assert!(matches!(status(hashes[1]).await, BlobStatus::Complete { .. }));
    }
}

/// Le son se lit pendant la réception, à l'octet près, et une lecture en attente s'interrompt.
#[tokio::test(flavor = "multi_thread")]
async fn incoming_file_is_read_before_the_transfer_ends() {
    use crate::audio_decode::verify_incoming_audio;
    use std::io::{Read, Seek, SeekFrom};
    use std::sync::atomic::{AtomicBool, Ordering};

    let net = TestNet::new();
    let host = net.host(room_with_tracks(0), None).await;
    let (guest, joined) = net.join(&host.ticket, None).await;
    joined.expect("entrée");
    let source = net.root.join("source.wav");
    let content = wav_bytes(3_000_000);
    std::fs::write(&source, &content).expect("écriture");
    let hash = Hash::new(&content).to_string();

    let transfers = guest.transfers().expect("session");
    let (arrival, arrived) = tokio::sync::watch::channel(Arrival::default());
    assert!(transfers.incoming_file(&hash, Some("ogg"), arrived.clone()).is_none());
    let file = transfers.incoming_file(&hash, Some("wav"), arrived.clone()).expect("format");

    // Ouvert avant que l'hôte ne partage quoi que ce soit.
    let mut reader = file.open(Arc::default());
    let reading = tokio::task::spawn_blocking(move || {
        let mut copy = Vec::new();
        reader.read_to_end(&mut copy).expect("lecture");
        reader.seek(SeekFrom::Start(1_000_000)).expect("retour");
        let mut again = [0; 64];
        reader.read_exact(&mut again).expect("relecture");
        (copy, again)
    });
    let stop = Arc::new(AtomicBool::new(false));
    let mut waiting = file.open(Arc::clone(&stop));
    let stopped = tokio::task::spawn_blocking(move || waiting.read(&mut [0; 16]).is_err());
    stop.store(true, Ordering::Relaxed);
    assert!(timeout(WAIT, stopped).await.expect("lecture bloquée").expect("fil"));

    host.manager
        .transfers()
        .expect("session")
        .share_file(&source)
        .await
        .expect("partage");
    let provider = vec![guest.host_endpoint_id().expect("hôte")];
    let cache = net.root.join("cache");
    let download =
        transfers.download_blob_to_file(&hash, provider, &cache, Uuid::new_v4(), Some("wav"), None);
    let (path, ()) = tokio::join!(download, transfers.follow(&hash, &arrival));
    path.expect("téléchargement");
    assert!(file.arrival().is_complete());
    let (copy, again) = timeout(WAIT, reading).await.expect("lecture bloquée").expect("fil");
    assert!(copy == content);
    assert_eq!(again, content[1_000_000..1_000_064]);

    // L'en-tête et le contrôle du contenu n'ont pas besoin de la fin du fichier.
    let (_partial, arrived) = tokio::sync::watch::channel(Arrival {
        available: 400_000,
        size: content.len() as u64,
        failed: false,
    });
    let file = transfers.incoming_file(&hash, Some("wav"), arrived).expect("format");
    let checked =
        tokio::task::spawn_blocking(move || verify_incoming_audio(&file, Arc::default()));
    timeout(WAIT, checked).await.expect("contrôle bloqué").expect("fil").expect("audio");
}
