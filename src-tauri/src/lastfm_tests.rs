use std::sync::Arc;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::*;

/// Faux serveur last.fm : donne les réponses dans l'ordre et garde les formulaires reçus.
async fn fake_lastfm(answers: &'static [&'static str]) -> (Lastfm, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let url = format!("http://{}/", listener.local_addr().expect("addr"));
    let received = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&received);
    tokio::spawn(async move {
        for answer in answers {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let mut request = String::new();
            let mut buffer = [0u8; 16_384];
            loop {
                let read = socket.read(&mut buffer).await.expect("read");
                request.push_str(&String::from_utf8_lossy(&buffer[..read]));
                let Some((head, body)) = request.split_once("\r\n\r\n") else {
                    continue;
                };
                let length: usize = head
                    .lines()
                    .find_map(|l| l.to_lowercase().strip_prefix("content-length: ").map(str::to_string))
                    .and_then(|l| l.parse().ok())
                    .expect("content-length");
                if body.len() >= length {
                    log.lock().expect("log").push(body.to_string());
                    break;
                }
            }
            // Les erreurs de last.fm arrivent avec un statut 403.
            let status = if answer.contains("error") { "403 Forbidden" } else { "200 OK" };
            let reply = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                answer.len()
            );
            socket.write_all(reply.as_bytes()).await.expect("write");
        }
    });
    let dir = std::env::temp_dir().join(format!("lastfm-test-{}", uuid::Uuid::new_v4()));
    let keys = ApiKeys {
        key: "cle".to_string(),
        secret: "secret".to_string(),
    };
    (Lastfm::with_api(StorageManager::new(dir), url, Some(keys)), received)
}

fn connected(lastfm: &Lastfm) {
    lastfm.inner().account = LastfmAccount {
        username: Some("jules".to_string()),
        session_key: Some("session".to_string()),
        waiting: Vec::new(),
    };
}

fn scrobble(title: &str) -> Scrobble {
    Scrobble {
        song: Song {
            artist: "Sigur Rós".to_string(),
            title: title.to_string(),
            album: None,
        },
        started_at: now_unix_secs(),
        duration_secs: 200,
        chosen_by_user: false,
    }
}

const ACCEPTED: &str = r#"{"scrobbles":{"@attr":{"accepted":1,"ignored":0},"scrobble":{}}}"#;

#[test]
fn signs_sorted_parameters_with_the_secret() {
    // md5("api_keyxxxmethodauth.getSessiontokenyyyilovecher"), forme donnée par la documentation.
    let params = BTreeMap::from([("token", "yyy"), ("method", "auth.getSession"), ("api_key", "xxx")]);
    let expected = Md5::digest("api_keyxxxmethodauth.getSessiontokenyyyilovecher");
    let expected: String = expected.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(sign(&params, "ilovecher"), expected);
    assert_eq!(sign(&BTreeMap::new(), "abc"), "900150983cd24fb0d6963f7d28e17f72");
}

#[tokio::test]
async fn connects_once_the_user_agrees_and_remembers_the_account() {
    let (lastfm, received) = fake_lastfm(&[
        r#"{"token":"jeton-1"}"#,
        r#"{"message":"This token has not been authorized","error":14}"#,
        r#"{"session":{"subscriber":0,"name":"jules","key":"session"}}"#,
    ])
    .await;
    let (page, token, attempt) = lastfm.start_connection().await.expect("jeton");
    assert_eq!(page, "https://www.last.fm/api/auth/?api_key=cle&token=jeton-1");
    assert_eq!(lastfm.status().auth_url, Some(page));

    lastfm.poll_session(&token, attempt, Duration::ZERO).await;
    let status = lastfm.status();
    assert_eq!(status.username.as_deref(), Some("jules"));
    assert!(!status.needs_reconnect && status.auth_url.is_none());
    assert_eq!(lastfm.storage.load_lastfm().session_key.as_deref(), Some("session"));
    assert!(received.lock().expect("log")[2].contains("token=jeton-1"));

    lastfm.disconnect();
    assert_eq!(lastfm.storage.load_lastfm(), LastfmAccount::default());
}

#[tokio::test]
async fn a_cancelled_connection_changes_nothing() {
    let (lastfm, _) = fake_lastfm(&[r#"{"token":"jeton"}"#]).await;
    let (_, token, attempt) = lastfm.start_connection().await.expect("jeton");
    lastfm.cancel_connection();
    lastfm.poll_session(&token, attempt, Duration::ZERO).await;
    assert_eq!(lastfm.status().username, None);
    assert_eq!(lastfm.status().auth_url, None);
}

#[tokio::test]
async fn unsent_scrobbles_wait_on_disk_then_leave_once() {
    let (lastfm, received) =
        fake_lastfm(&[r#"{"message":"Service Offline","error":11}"#, ACCEPTED]).await;
    connected(&lastfm);
    lastfm.add(scrobble("Hoppípolla"));
    lastfm.send_waiting().await;
    assert_eq!(lastfm.storage.load_lastfm().waiting.len(), 1);

    lastfm.send_waiting().await;
    assert!(lastfm.storage.load_lastfm().waiting.is_empty());
    lastfm.send_waiting().await;

    let received = received.lock().expect("log");
    assert_eq!(received.len(), 2);
    let form: BTreeMap<String, String> =
        url::form_urlencoded::parse(received[1].as_bytes()).into_owned().collect();
    assert_eq!(form["track[0]"], "Hoppípolla");
    assert_eq!(form["chosenByUser[0]"], "0");
    assert_eq!(form["format"], "json");
    let signed: BTreeMap<&str, &str> = form
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .filter(|(name, _)| !["format", "api_sig"].contains(name))
        .collect();
    assert_eq!(form["api_sig"], sign(&signed, "secret"));
}

#[tokio::test]
async fn sends_at_most_fifty_scrobbles_at_a_time() {
    let (lastfm, received) = fake_lastfm(&[ACCEPTED, ACCEPTED]).await;
    connected(&lastfm);
    for i in 0..60 {
        lastfm.add(scrobble(&format!("Titre {i}")));
    }
    lastfm.send_waiting().await;
    assert_eq!(lastfm.status().waiting, 0);
    let received = received.lock().expect("log");
    assert!(received[0].contains("Titre+49") && !received[0].contains("Titre+50"));
    assert!(received[1].contains("Titre+59"));
}

#[tokio::test]
async fn a_revoked_access_keeps_scrobbles_for_the_same_account_only() {
    let (lastfm, _) = fake_lastfm(&[
        r#"{"message":"Invalid session key","error":9}"#,
        r#"{"session":{"name":"autre","key":"session-2"}}"#,
    ])
    .await;
    connected(&lastfm);
    lastfm.add(scrobble("Hoppípolla"));
    lastfm.send_waiting().await;
    let status = lastfm.status();
    assert!(status.needs_reconnect && lastfm.is_active());
    assert_eq!(status.waiting, 1);

    lastfm.poll_session("jeton", 0, Duration::ZERO).await;
    assert_eq!(lastfm.status().username.as_deref(), Some("autre"));
    assert_eq!(lastfm.status().waiting, 0);
}

#[tokio::test]
async fn malformed_or_too_old_scrobbles_are_dropped() {
    let (lastfm, _) = fake_lastfm(&[r#"{"message":"Invalid parameters","error":6}"#]).await;
    connected(&lastfm);
    let mut old = scrobble("Ancien");
    old.started_at -= MAX_AGE_SECS + 60;
    lastfm.add(old);
    lastfm.add(scrobble("Refusé"));
    lastfm.send_waiting().await;
    assert_eq!(lastfm.status().waiting, 0);
}
