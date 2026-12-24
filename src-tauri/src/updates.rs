//! Annonce des nouvelles versions : l'app demande à GitHub le numéro de la dernière release
//! publiée. Elle ne télécharge et n'installe rien elle-même.

use std::time::Duration;

use anyhow::Result;
use semver::Version;
use serde::Deserialize;
use tauri::AppHandle;

/// GitHub n'y compte ni les brouillons ni les pré-releases.
const LATEST_RELEASE: &str =
    "https://api.github.com/repos/nujabesk-prog/Your-music-sucks/releases/latest";

#[derive(Deserialize)]
struct Release {
    tag_name: String,
}

/// Numéro de la dernière version publiée, si elle est plus récente que celle-ci.
/// Un échec (hors ligne, GitHub injoignable) ne se voit que dans le journal.
#[tauri::command]
pub async fn find_new_version(app: AppHandle) -> Option<String> {
    match latest_tag(LATEST_RELEASE).await {
        Ok(tag) => newer_version(&tag, &app.package_info().version),
        Err(err) => {
            tracing::info!("Recherche d'une nouvelle version impossible : {err:#}");
            None
        }
    }
}

async fn latest_tag(url: &str) -> Result<String> {
    // GitHub refuse les requêtes sans nom d'application. Le numéro de version n'y est pas.
    let http = reqwest::Client::builder()
        .user_agent("YourMusicSucks")
        .timeout(Duration::from_secs(15))
        .build()?;
    let release: Release = http.get(url).send().await?.error_for_status()?.json().await?;
    Ok(release.tag_name)
}

/// Lit un tag comme `v0.3.0` et le garde s'il désigne une version après `current`.
fn newer_version(tag: &str, current: &Version) -> Option<String> {
    let version = Version::parse(tag.strip_prefix('v').unwrap_or(tag)).ok()?;
    (version > *current).then(|| version.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_later_version_is_announced() {
        let current = Version::new(0, 2, 9);
        assert_eq!(newer_version("v0.2.10", &current), Some("0.2.10".to_string()));
        assert_eq!(newer_version("1.0.0", &current), Some("1.0.0".to_string()));
        for tag in ["v0.2.9", "v0.2.1", "v0.2.9-beta", "", "v1", "nightly"] {
            assert_eq!(newer_version(tag, &current), None, "{tag}");
        }
    }

    /// Répond une seule fois `response`, puis rend l'en-tête de la requête reçue.
    async fn answer_once(response: String) -> (String, tokio::task::JoinHandle<String>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let url = format!("http://{}/latest", listener.local_addr().expect("adresse"));
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.expect("connexion");
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                assert_ne!(stream.read_buf(&mut request).await.expect("lecture"), 0);
            }
            stream.write_all(response.as_bytes()).await.expect("réponse");
            String::from_utf8(request).expect("texte").to_lowercase()
        });
        (url, server)
    }

    fn http_response(status: &str, body: &str) -> String {
        let length = body.len();
        format!("HTTP/1.1 {status}\r\ncontent-length: {length}\r\nconnection: close\r\n\r\n{body}")
    }

    #[tokio::test]
    async fn the_request_says_nothing_about_the_user() {
        let body = r#"{"tag_name":"v0.3.0","name":"0.3.0","assets":[]}"#;
        let (url, server) = answer_once(http_response("200 OK", body)).await;
        assert_eq!(latest_tag(&url).await.expect("tag"), "v0.3.0");

        let request = server.await.expect("requête");
        let names: Vec<_> = request.lines().filter_map(|l| Some(l.split_once(": ")?.0)).collect();
        assert!(request.contains("user-agent: yourmusicsucks\r\n"), "{request}");
        assert!(names.iter().all(|n| ["user-agent", "accept", "host"].contains(n)), "{request}");
    }

    #[tokio::test]
    async fn a_refusal_or_an_unknown_answer_is_an_error() {
        for (status, body) in [("403 Forbidden", "{}"), ("200 OK", "{}"), ("200 OK", "<html>")] {
            let (url, _server) = answer_once(http_response(status, body)).await;
            assert!(latest_tag(&url).await.is_err(), "{status} {body}");
        }
    }
}
