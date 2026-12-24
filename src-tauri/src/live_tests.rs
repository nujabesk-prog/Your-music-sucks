use iroh::address_lookup::memory::MemoryLookup;
use iroh::endpoint::presets;
use iroh::protocol::Router;
use iroh::RelayMode;

use super::*;
use crate::live_codec::{LiveDecoder, LiveEncoder, FULL_BITS, LIGHT_BITS};

const FORMAT_48K: LiveFormat = LiveFormat {
    sample_rate: 48_000,
    channels: 2,
};

async fn endpoint(lookup: &MemoryLookup) -> Endpoint {
    let endpoint = Endpoint::builder(presets::Minimal)
        .relay_mode(RelayMode::Disabled)
        .address_lookup(lookup.clone())
        .bind()
        .await
        .expect("bind");
    lookup.set_endpoint_info(endpoint.addr());
    endpoint
}

fn only(member: EndpointId) -> Membership {
    Arc::new(move |peer| Box::pin(async move { peer == member }))
}

fn block(sound: &[u8]) -> LiveBlock {
    LiveBlock {
        format: FORMAT_48K,
        full: Bytes::copy_from_slice(sound),
        light: None,
    }
}

async fn wait_for_listener(sender: &LiveSender) {
    tokio::time::timeout(IO_TIMEOUT, async {
        while !sender.has_listeners() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("aucun auditeur");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_hears_every_block_until_the_live_ends() {
    let lookup = MemoryLookup::new();
    let (performer, guest) = (endpoint(&lookup).await, endpoint(&lookup).await);
    let live = LiveBroadcaster::default();
    let _router = Router::builder(performer.clone()).accept(LIVE_ALPN, live.clone()).spawn();

    let track_id = Uuid::new_v4();
    let sender = live.open(track_id, only(guest.id()));
    let (packets, received) = mpsc::sync_channel(100);
    let performer_id = performer.id();
    let listening = tokio::spawn(async move {
        let mut heard = 0;
        listen(&guest, performer_id, track_id, IO_TIMEOUT, &packets, || heard += 1).await?;
        Ok::<_, anyhow::Error>(heard)
    });
    wait_for_listener(&sender).await;

    let mut encoder = LiveEncoder::new(FORMAT_48K, FULL_BITS).expect("codeur");
    let sent: Vec<Vec<f32>> = (0..10)
        .map(|n| (0..1_920).map(|i| ((i * n) % 200) as f32 / 256.0).collect())
        .collect();
    for sound in &sent {
        sender.send(block(&encoder.encode(sound).expect("codage")));
    }
    drop(sender);

    assert_eq!(listening.await.expect("tâche").expect("fin normale"), 10);
    assert_eq!(received.recv(), Ok(LivePacket::Format(FORMAT_48K)));
    let mut decoder = LiveDecoder::new(FORMAT_48K).expect("décodeur");
    for sound in &sent {
        let Ok(LivePacket::Sound(coded)) = received.recv() else {
            panic!("bloc attendu");
        };
        assert_eq!(decoder.decode(coded).expect("décodage"), sound);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_listens_without_being_a_member_of_a_room_on_air() {
    let lookup = MemoryLookup::new();
    let (performer, stranger) = (endpoint(&lookup).await, endpoint(&lookup).await);
    let live = LiveBroadcaster::default();
    let _router = Router::builder(performer.clone()).accept(LIVE_ALPN, live.clone()).spawn();
    let (packets, received) = mpsc::sync_channel(100);
    let track_id = Uuid::new_v4();
    let try_listening = |track_id| {
        let (stranger, performer, packets) = (stranger.clone(), performer.id(), packets.clone());
        async move { listen(&stranger, performer, track_id, IO_TIMEOUT, &packets, || ()).await }
    };

    assert!(try_listening(track_id).await.is_err(), "aucun live en cours");
    let sender = live.open(track_id, only(performer.id()));
    sender.send(block(b"secret"));
    assert!(try_listening(track_id).await.is_err(), "pas membre");
    drop(sender);
    let sender = live.open(track_id, only(stranger.id()));
    assert!(try_listening(Uuid::new_v4()).await.is_err(), "autre live");
    drop(sender);
    assert!(try_listening(track_id).await.is_err(), "live terminé");
    assert!(received.try_recv().is_err());
}

/// Un auditeur qui ne lit plus ne retient ni la personne en live ni les autres, puis reçoit la
/// version allégée.
#[tokio::test(flavor = "multi_thread")]
async fn a_slow_listener_falls_back_to_the_light_version() {
    let lookup = MemoryLookup::new();
    let (performer, guest) = (endpoint(&lookup).await, endpoint(&lookup).await);
    let live = LiveBroadcaster::default();
    let _router = Router::builder(performer.clone()).accept(LIVE_ALPN, live.clone()).spawn();
    let track_id = Uuid::new_v4();
    let sender = live.open(track_id, only(guest.id()));

    let transport = QuicTransportConfig::builder()
        .stream_receive_window(20_000u32.into())
        .build();
    let options = ConnectOptions::new().with_transport_config(transport);
    let conn = guest
        .connect_with_opts(performer.id(), LIVE_ALPN, options)
        .await
        .expect("options")
        .await
        .expect("connexion");
    let (mut send, mut recv) = conn.open_bi().await.expect("flux");
    let request = serde_json::to_vec(&ListenRequest { track_id }).expect("demande");
    send.write_all(&request).await.expect("envoi");
    send.finish().expect("fin");
    wait_for_listener(&sender).await;

    assert!(!sender.needs_light());
    for _ in 0..200 {
        sender.send(block(&[0; 6_000]));
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    // La lecture reprend : le retard est constaté, le bloc suivant part en version allégée.
    let reading = tokio::spawn(async move {
        loop {
            match read_message(&mut recv).await.expect("lecture") {
                Some((SOUND, sound)) if sound == b"leger" => return true,
                Some(_) => {}
                None => return false,
            }
        }
    });
    tokio::time::timeout(IO_TIMEOUT, async {
        while !sender.needs_light() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("retard non constaté");
    let mut light = block(&[0; 6_000]);
    light.light = Some(Bytes::from_static(b"leger"));
    sender.send(light);
    assert!(tokio::time::timeout(IO_TIMEOUT, reading).await.expect("délai").expect("tâche"));

    conn.close(0u32.into(), b"parti");
    tokio::time::timeout(IO_TIMEOUT, async {
        while sender.needs_light() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("auditeur parti mais encore compté");
}

#[test]
fn light_blocks_are_smaller() {
    let sound: Vec<f32> = (0..1_920).map(|i| (i as f32 * 0.37).sin() * 0.5).collect();
    let size = |bits| {
        let mut encoder = LiveEncoder::new(FORMAT_48K, bits).expect("codeur");
        encoder.encode(&sound).expect("codage").len()
    };
    assert!(size(LIGHT_BITS) * 10 < size(FULL_BITS) * 8);
}
