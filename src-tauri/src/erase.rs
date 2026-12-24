//! Effacement de toutes les données de l'application, depuis les réglages.
//!
//! L'application ouverte garde des fichiers en main (WebView2 sous Windows) et en recrée. Une
//! seconde copie de l'exécutable, sans fenêtre, attend donc sa fermeture avant d'effacer.

use std::ffi::OsStr;
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

use crate::storage::StorageManager;

/// Argument qui lance l'effacement au lieu de l'application.
pub const ERASE_ARG: &str = "--erase-data";
/// Présent dans le nom de tous les dossiers de l'application. Rien d'autre n'est effacé.
const APP_MARKER: &str = "los-rodillos-player";
/// WebView2 peut garder ses fichiers ouverts quelques secondes après la fermeture.
const ATTEMPTS: u32 = 20;
const RETRY_DELAY: Duration = Duration::from_secs(1);

/// Ce qui part, et ce qui reste même à l'intérieur d'un dossier effacé.
#[derive(Debug, Serialize, Deserialize)]
struct ErasePlan {
    targets: Vec<PathBuf>,
    keep: Vec<PathBuf>,
}

impl ErasePlan {
    fn new(app: &AppHandle, storage: &StorageManager) -> Self {
        let paths = app.path();
        let mut targets = vec![storage.data_dir().to_path_buf()];
        // Sous Windows, les données de WebView2 sont dans le dossier local.
        targets.extend(
            [
                paths.app_local_data_dir(),
                paths.app_config_dir(),
                paths.app_cache_dir(),
                paths.app_log_dir(),
            ]
            .into_iter()
            .flatten(),
        );
        // macOS range aussi des données de la webview et de la fenêtre à part.
        #[cfg(target_os = "macos")]
        if let Ok(home) = paths.home_dir() {
            let id = &app.config().identifier;
            let library = home.join("Library");
            targets.extend([
                library.join("WebKit").join(id),
                library.join("HTTPStorages").join(id),
                library.join("HTTPStorages").join(format!("{id}.binarycookies")),
                library.join("Preferences").join(format!("{id}.plist")),
                library.join("Saved Application State").join(format!("{id}.savedState")),
            ]);
        }
        targets.sort();
        targets.dedup();

        let settings = storage.load_settings();
        let mut keep = settings.pinned_folders;
        keep.extend(settings.save_folder);
        keep.extend(storage.load_favorites().into_iter().filter_map(|f| f.file_path));
        Self { targets, keep }
    }

    fn run(&self) -> io::Result<()> {
        // Les chemins sont comparés entre eux : liens suivis et casse du disque.
        let real = |path: &PathBuf| fs::canonicalize(path).unwrap_or_else(|_| path.clone());
        let keep: Vec<PathBuf> = self.keep.iter().map(real).collect();
        let mut result = Ok(());
        for target in self.targets.iter().filter(|target| is_app_path(target)) {
            let target = real(target);
            let erased = if keep.contains(&target) {
                // Les morceaux sont rangés au milieu des données : seules celles-ci partent.
                StorageManager::new(target)
                    .own_entries()
                    .iter()
                    .try_for_each(|entry| erase(entry, &keep))
            } else {
                erase(&target, &keep)
            };
            // Un dossier bloqué n'empêche pas d'effacer les autres.
            result = result.and(erased);
        }
        result
    }
}

fn is_app_path(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.to_string_lossy().contains(APP_MARKER))
}

/// Efface `path`, sauf les chemins de `keep`. Un lien est retiré, jamais suivi.
fn erase(path: &Path, keep: &[PathBuf]) -> io::Result<()> {
    if keep.iter().any(|kept| kept == path) {
        return Ok(());
    }
    let erased = match fs::symlink_metadata(path) {
        Err(err) => Err(err),
        Ok(meta) if !meta.is_dir() => fs::remove_file(path),
        Ok(_) if keep.iter().any(|kept| kept.starts_with(path)) => {
            let mut result = Ok(());
            for entry in fs::read_dir(path)? {
                result = result.and(erase(&entry?.path(), keep));
            }
            result
        }
        Ok(_) => fs::remove_dir_all(path),
    };
    match erased {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Prépare l'effacement, qui commence quand l'application se ferme.
/// Rien n'est effacé si cette fonction échoue.
pub fn schedule(app: &AppHandle, storage: &StorageManager) -> Result<()> {
    let plan = serde_json::to_string(&ErasePlan::new(app, storage))?;
    // Le programme d'une AppImage disparaît avec elle : c'est l'AppImage qu'il faut relancer.
    let program = match std::env::var_os("APPIMAGE") {
        Some(appimage) => PathBuf::from(appimage),
        None => std::env::current_exe()?,
    };
    let mut child = Command::new(program)
        .arg(ERASE_ARG)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .context("Lancement de l'effacement impossible")?;
    let mut stdin = child.stdin.take().context("Entrée absente")?;
    let stdout = child.stdout.take().context("Sortie absente")?;
    writeln!(stdin, "{plan}")?;
    let mut answer = String::new();
    BufReader::new(stdout).read_line(&mut answer)?;
    if answer.trim() != "ready" {
        return Err(anyhow!("Le programme d'effacement n'a pas démarré"));
    }
    // Le système ferme ce tuyau à la fin de l'application : c'est le signal attendu.
    std::mem::forget(stdin);
    Ok(())
}

/// Vrai si ce lancement sert à effacer les données ; l'effacement est alors terminé.
pub fn run_if_requested() -> bool {
    if std::env::args_os().nth(1).as_deref() != Some(OsStr::new(ERASE_ARG)) {
        return false;
    }
    if let Err(err) = wait_and_erase() {
        tracing::error!("Effacement des données incomplet : {err:#}");
    }
    true
}

fn wait_and_erase() -> Result<()> {
    let mut stdin = io::stdin().lock();
    let mut line = String::new();
    stdin.read_line(&mut line)?;
    let plan: ErasePlan = serde_json::from_str(&line).context("Consigne illisible")?;
    println!("ready");
    io::stdout().flush()?;
    // Se termine à la fermeture de l'application.
    stdin.read_to_end(&mut Vec::new())?;

    let mut result = Ok(());
    for attempt in 0..ATTEMPTS {
        if attempt > 0 {
            std::thread::sleep(RETRY_DELAY);
        }
        let previous = std::mem::replace(&mut result, plan.run());
        // Un second passage reprend ce que la webview a écrit en se fermant.
        if attempt > 0 && previous.is_ok() && result.is_ok() {
            break;
        }
    }
    result.context("Des fichiers sont restés")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Dossier jetable qui contient les données de l'application.
    struct Fixture {
        root: PathBuf,
        data: PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("yms-erase-{}", uuid::Uuid::new_v4()));
            let data = root.join("dev.nomaiden.los-rodillos-player");
            let fixture = Self { root, data };
            fixture.write("settings.json");
            fixture.write("tools/yt-dlp");
            fixture.write("WebKitCache/Version 16/blob");
            fixture
        }

        fn write(&self, relative: &str) -> PathBuf {
            let path = self.data.join(relative);
            fs::create_dir_all(path.parent().expect("parent")).expect("dossier");
            fs::write(&path, b"x").expect("fichier");
            path
        }

        fn erase(&self, keep: &[PathBuf]) {
            ErasePlan {
                targets: vec![self.data.clone(), self.root.join("absent-los-rodillos-player")],
                keep: keep.to_vec(),
            }
            .run()
            .expect("effacement");
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn everything_goes_but_the_neighbours_stay() {
        let fixture = Fixture::new();
        let neighbour = fixture.root.join("autre-app");
        fs::write(&neighbour, b"x").expect("voisin");
        fixture.erase(&[fixture.root.join("Musique")]);
        assert!(!fixture.data.exists());
        assert!(neighbour.exists());
    }

    #[test]
    fn a_save_folder_inside_the_data_is_kept() {
        let fixture = Fixture::new();
        let song = fixture.write("tools/Ma musique/morceau.flac");
        fixture.erase(&[song.parent().expect("parent").to_path_buf()]);
        assert!(song.exists());
        assert!(!fixture.data.join("tools/yt-dlp").exists());
        assert!(!fixture.data.join("settings.json").exists());
        assert!(!fixture.data.join("WebKitCache").exists());
    }

    #[test]
    fn songs_saved_among_the_data_are_kept() {
        let fixture = Fixture::new();
        let song = fixture.write("morceau.flac");
        fixture.erase(&[fixture.data.clone()]);
        assert!(song.exists());
        assert!(!fixture.data.join("tools").exists());
        assert!(!fixture.data.join("settings.json").exists());
    }

    #[test]
    fn a_folder_without_the_app_name_is_never_erased() {
        let fixture = Fixture::new();
        ErasePlan {
            targets: vec![fixture.root.clone()],
            keep: Vec::new(),
        }
        .run()
        .expect("effacement");
        assert!(fixture.data.join("settings.json").exists());
    }

    #[cfg(unix)]
    #[test]
    fn links_are_removed_without_touching_what_they_point_to() {
        let fixture = Fixture::new();
        let music = fixture.root.join("Musique");
        fs::create_dir(&music).expect("dossier");
        fs::write(music.join("morceau.flac"), b"x").expect("morceau");
        std::os::unix::fs::symlink(&music, fixture.data.join("lien")).expect("lien");
        fixture.erase(&[fixture.data.join("lien")]);
        assert!(!fixture.data.exists());
        assert!(music.join("morceau.flac").exists());
    }
}
