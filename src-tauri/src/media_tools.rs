//! Outils de `!play` : `yt-dlp` et le moteur JavaScript dont il a besoin pour YouTube.
//!
//! Ils ne sont pas dans l'installeur : l'application les télécharge au premier lien, puis tient
//! `yt-dlp` à jour, car une version ancienne cesse vite de fonctionner avec YouTube.
//! Un `yt-dlp` déjà installé sur l'ordinateur est utilisé tel quel, sans téléchargement.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::sync::Mutex;

const YTDLP_RELEASE: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download";
const QUICKJS_RELEASE: &str = "https://github.com/quickjs-ng/quickjs/releases/download/v0.18.0";

/// Fichiers à télécharger pour un système : `yt-dlp`, puis QuickJS et son empreinte SHA-256.
struct Assets {
    ytdlp: &'static str,
    quickjs: &'static str,
    quickjs_sha256: &'static str,
}

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
const ASSETS: Option<Assets> = Some(Assets {
    ytdlp: "yt-dlp.exe",
    quickjs: "qjs-windows-x86_64.exe",
    quickjs_sha256: "ff03398d74ea6e6bd3a8e58058f7003225abcac229d7d57775b7aaae812a49c7",
});
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const ASSETS: Option<Assets> = Some(Assets {
    ytdlp: "yt-dlp_macos",
    quickjs: "qjs-darwin-arm64",
    quickjs_sha256: "91fe89916d3b0a6c01c4dc8382a99c3c1fd91ecfc214aa81ca051902bcce590d",
});
#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
const ASSETS: Option<Assets> = Some(Assets {
    ytdlp: "yt-dlp_macos",
    quickjs: "qjs-darwin-x86_64",
    quickjs_sha256: "fa2c5dc78095daff566b32fab995ced12927875253b84216b91b834af2ef2b74",
});
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const ASSETS: Option<Assets> = Some(Assets {
    ytdlp: "yt-dlp_linux",
    quickjs: "qjs-linux-x86_64",
    quickjs_sha256: "85ded23b9fabe8c1644fc40a8d2bbdd71157affcbd807359c618cc717ee24d7d",
});
#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
const ASSETS: Option<Assets> = Some(Assets {
    ytdlp: "yt-dlp_linux_aarch64",
    quickjs: "qjs-linux-aarch64",
    quickjs_sha256: "2c005c7171424a598d31c53c8dc4a0ae2e4958eb6fbb37908c885a307c78187c",
});
#[cfg(not(any(
    all(target_os = "windows", target_arch = "x86_64"),
    all(
        any(target_os = "macos", target_os = "linux"),
        any(target_arch = "x86_64", target_arch = "aarch64")
    ),
)))]
const ASSETS: Option<Assets> = None;

#[derive(Debug, Clone)]
pub struct MediaTools {
    dir: PathBuf,
    http: reqwest::Client,
    /// Un seul téléchargement à la fois.
    lock: Arc<Mutex<()>>,
}

impl MediaTools {
    pub fn new(dir: PathBuf) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(30))
            .build()
            .unwrap_or_default();
        Self {
            dir,
            http,
            lock: Arc::default(),
        }
    }

    fn ytdlp_path(&self) -> PathBuf {
        self.dir.join(exe_name("yt-dlp"))
    }

    fn quickjs_path(&self) -> PathBuf {
        self.dir.join(exe_name("qjs"))
    }

    /// Empreinte officielle du `yt-dlp` en place, écrite une fois l'installation terminée.
    fn installed_hash_path(&self) -> PathBuf {
        self.dir.join("yt-dlp.sha256")
    }

    fn is_installed(&self) -> bool {
        self.ytdlp_path().is_file()
            && self.quickjs_path().is_file()
            && self.installed_hash_path().is_file()
    }

    /// Vrai si `!play` peut servir sans rien télécharger.
    pub fn is_ready(&self) -> bool {
        self.is_installed() || is_in_path(&exe_name("yt-dlp"))
    }

    /// Commande `yt-dlp` : la copie de l'application, sinon celle de l'ordinateur.
    pub fn ytdlp_command(&self) -> Command {
        let mut cmd;
        if self.is_installed() {
            cmd = Command::new(self.ytdlp_path());
            let mut runtime = std::ffi::OsString::from("quickjs:");
            runtime.push(self.quickjs_path());
            cmd.arg("--js-runtimes").arg(runtime);
            // Rangé avec le reste des données, pour partir avec elles.
            cmd.arg("--cache-dir").arg(self.dir.join("cache"));
        } else {
            cmd = Command::new("yt-dlp");
        }
        // L'AppImage règle ces variables pour elle-même ; elles casseraient un programme extérieur.
        if std::env::var_os("APPIMAGE").is_some() {
            for name in ["LD_LIBRARY_PATH", "PYTHONHOME", "PYTHONPATH"] {
                cmd.env_remove(name);
            }
        }
        // Sans flash de console sous Windows.
        #[cfg(target_os = "windows")]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        cmd
    }

    /// Télécharge les outils s'ils manquent.
    pub async fn ensure(&self) -> Result<()> {
        if self.is_ready() {
            return Ok(());
        }
        let _guard = self.lock.lock().await;
        if self.is_ready() {
            return Ok(());
        }
        let assets = ASSETS.context("aucun yt-dlp publié pour ce système")?;
        tokio::fs::create_dir_all(&self.dir).await?;
        self.download(
            &format!("{QUICKJS_RELEASE}/{}", assets.quickjs),
            &self.quickjs_path(),
            assets.quickjs_sha256,
        )
        .await?;
        let latest = self.latest_ytdlp_hash(&assets).await?;
        self.install_ytdlp(&assets, &latest).await
    }

    /// Remplace le `yt-dlp` de l'application si une version plus récente existe.
    /// Renvoie vrai s'il a changé.
    pub async fn update(&self) -> Result<bool> {
        if !self.is_installed() {
            return Ok(false);
        }
        let _guard = self.lock.lock().await;
        let assets = ASSETS.context("aucun yt-dlp publié pour ce système")?;
        let latest = self.latest_ytdlp_hash(&assets).await?;
        let installed = tokio::fs::read_to_string(self.installed_hash_path()).await?;
        if installed.trim() == latest {
            return Ok(false);
        }
        self.install_ytdlp(&assets, &latest).await?;
        Ok(true)
    }

    async fn install_ytdlp(&self, assets: &Assets, sha256: &str) -> Result<()> {
        self.download(
            &format!("{YTDLP_RELEASE}/{}", assets.ytdlp),
            &self.ytdlp_path(),
            sha256,
        )
        .await?;
        tokio::fs::write(self.installed_hash_path(), sha256).await?;
        Ok(())
    }

    async fn latest_ytdlp_hash(&self, assets: &Assets) -> Result<String> {
        let sums = self
            .http
            .get(format!("{YTDLP_RELEASE}/SHA2-256SUMS"))
            .send()
            .await?
            .error_for_status()?
            .text()
            .await?;
        find_hash(&sums, assets.ytdlp).ok_or_else(|| anyhow!("empreinte de yt-dlp introuvable"))
    }

    /// Télécharge `url` et ne le met en place que si son contenu a l'empreinte attendue.
    async fn download(&self, url: &str, dest: &Path, sha256: &str) -> Result<()> {
        let partial = dest.with_extension("part");
        let mut response = self.http.get(url).send().await?.error_for_status()?;
        let mut file = tokio::fs::File::create(&partial).await?;
        let mut hasher = Sha256::new();
        while let Some(chunk) = response.chunk().await? {
            hasher.update(&chunk);
            file.write_all(&chunk).await?;
        }
        file.sync_all().await?;
        drop(file);

        if to_hex(&hasher.finalize()) != sha256 {
            let _ = tokio::fs::remove_file(&partial).await;
            bail!("empreinte inattendue pour {url}");
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            tokio::fs::set_permissions(&partial, std::fs::Permissions::from_mode(0o755)).await?;
        }
        tokio::fs::rename(&partial, dest).await?;
        Ok(())
    }
}

fn exe_name(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

fn is_in_path(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(program).is_file()))
}

/// Cherche l'empreinte de `asset` dans un fichier `SHA2-256SUMS` (« empreinte  nom » par ligne).
fn find_hash(sums: &str, asset: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let (hash, name) = line.split_once(char::is_whitespace)?;
        let valid = hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit());
        (valid && name.trim() == asset).then(|| hash.to_ascii_lowercase())
    })
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_hash_matches_the_exact_asset_name() {
        let zip = "a".repeat(64);
        let bin = "B".repeat(64);
        let sums = format!("{zip}  yt-dlp_linux.zip\n{bin}  yt-dlp_linux\nxyz  yt-dlp.exe\n");
        assert_eq!(find_hash(&sums, "yt-dlp_linux"), Some("b".repeat(64)));
        assert_eq!(find_hash(&sums, "yt-dlp.exe"), None);
        assert_eq!(find_hash(&sums, "yt-dlp"), None);
    }

    /// Télécharge vraiment les outils (environ 45 Mo) :
    /// `cargo test --lib media_tools -- --ignored`
    #[tokio::test]
    #[ignore = "nécessite Internet"]
    async fn tools_are_downloaded_verified_and_updated() {
        let dir = std::env::temp_dir().join(format!("media-tools-{}", uuid::Uuid::new_v4()));
        let tools = MediaTools::new(dir.clone());
        let assets = ASSETS.expect("système pris en charge");
        tokio::fs::create_dir_all(&dir).await.expect("dossier");

        // Une empreinte fausse n'installe rien.
        let url = format!("{QUICKJS_RELEASE}/{}", assets.quickjs);
        let refused = tools
            .download(&url, &tools.quickjs_path(), &"0".repeat(64))
            .await;
        assert!(refused.is_err());
        assert_eq!(std::fs::read_dir(&dir).expect("lecture").count(), 0);

        tools
            .download(&url, &tools.quickjs_path(), assets.quickjs_sha256)
            .await
            .expect("QuickJS");
        let latest = tools.latest_ytdlp_hash(&assets).await.expect("empreinte");
        tools.install_ytdlp(&assets, &latest).await.expect("yt-dlp");
        assert!(tools.is_installed());

        let out = tools.ytdlp_command().arg("-v").output().await.expect("exécution");
        let log = String::from_utf8_lossy(&out.stderr).to_string();
        assert!(log.contains("JS runtimes: quickjs"), "{log}");

        assert!(!tools.update().await.expect("déjà à jour"));
        std::fs::write(tools.installed_hash_path(), "ancienne").expect("écriture");
        assert!(tools.update().await.expect("mise à jour"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
