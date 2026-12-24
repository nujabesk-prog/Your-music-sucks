//! Parcours des dossiers pour la fenêtre « Choisir un dossier » de l'application.
//! L'interface ne reçoit que des noms de dossiers : ni fichiers, ni dossiers cachés.

use std::fs::{self, DirEntry};
use std::io;
use std::path::{Component, Path, PathBuf};

use serde::Serialize;
use tauri::{AppHandle, Manager};

/// Au-delà, la liste est coupée : l'utilisateur peut encore saisir le chemin.
const MAX_FOLDERS: usize = 1000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Folder {
    pub name: String,
    pub path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FolderListing {
    pub path: PathBuf,
    pub parent: Option<PathBuf>,
    pub folders: Vec<Folder>,
    /// Vrai si le dossier en contient plus que la liste.
    pub truncated: bool,
}

/// Nature d'un raccourci. L'interface en choisit le libellé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PlaceKind {
    Home,
    Music,
    Downloads,
    Documents,
    Desktop,
    Drive,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Place {
    pub kind: PlaceKind,
    pub name: String,
    pub path: PathBuf,
}

fn folder_error(err: &io::Error) -> String {
    match err.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => "Dossier introuvable.",
        io::ErrorKind::PermissionDenied => "Accès à ce dossier refusé.",
        _ => "Impossible d'ouvrir ce dossier.",
    }
    .to_string()
}

/// Chemin complet, sans « . » ni « .. ». `~` désigne le dossier personnel.
fn normalize(raw: &str, home: Option<&Path>) -> Result<PathBuf, String> {
    let raw = Path::new(raw.trim());
    let full = match (raw.strip_prefix("~"), home) {
        (Ok(rest), Some(home)) => home.join(rest),
        _ => raw.to_path_buf(),
    };
    if !full.is_absolute() {
        return Err("Indiquez le chemin complet du dossier.".to_string());
    }
    let mut path = PathBuf::new();
    for part in full.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                path.pop();
            }
            part => path.push(part),
        }
    }
    Ok(path)
}

#[cfg(windows)]
fn is_hidden(entry: &DirEntry) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
    entry
        .metadata()
        .is_ok_and(|meta| meta.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0)
}

#[cfg(not(windows))]
fn is_hidden(_entry: &DirEntry) -> bool {
    false
}

/// Le dossier que représente `entry`, s'il est visible. Suit les liens symboliques.
fn visible_folder(entry: &DirEntry) -> Option<Folder> {
    // Un nom hors Unicode ne survivrait pas à l'aller-retour avec l'interface.
    let name = entry.file_name().into_string().ok()?;
    if name.starts_with('.') || is_hidden(entry) {
        return None;
    }
    let kind = entry.file_type().ok()?;
    let is_dir = kind.is_dir() || (kind.is_symlink() && entry.path().is_dir());
    is_dir.then(|| Folder {
        name,
        path: entry.path(),
    })
}

fn sub_folders(dir: &Path) -> io::Result<Vec<Folder>> {
    let mut folders: Vec<Folder> = fs::read_dir(dir)?
        .flatten()
        .filter_map(|entry| visible_folder(&entry))
        .collect();
    folders.sort_by_cached_key(|folder| folder.name.to_lowercase());
    Ok(folders)
}

/// Liste les dossiers visibles de `raw`, un chemin complet.
fn read_folder(raw: &str, home: Option<&Path>) -> Result<FolderListing, String> {
    let path = normalize(raw, home)?;
    let mut folders = sub_folders(&path).map_err(|err| folder_error(&err))?;
    let truncated = folders.len() > MAX_FOLDERS;
    folders.truncate(MAX_FOLDERS);
    Ok(FolderListing {
        parent: path.parent().map(Path::to_path_buf),
        path,
        folders,
        truncated,
    })
}

/// Crée le dossier `name` dans `parent` et retourne son chemin.
fn make_folder(parent: &str, name: &str) -> Result<PathBuf, String> {
    let name = name.trim();
    let invalid = name.is_empty()
        || name.starts_with('.')
        || name.ends_with('.')
        || name.contains(|c: char| c.is_control() || r#"<>:"/\|?*"#.contains(c));
    if invalid {
        return Err("Ce nom de dossier n'est pas valide.".to_string());
    }
    let path = normalize(parent, None)?.join(name);
    fs::create_dir(&path).map_err(|err| match err.kind() {
        io::ErrorKind::AlreadyExists => "Ce nom est déjà pris.".to_string(),
        io::ErrorKind::PermissionDenied => "Impossible de créer un dossier ici.".to_string(),
        _ => folder_error(&err),
    })?;
    Ok(path)
}

/// Disques branchés : lettres sous Windows, volumes sous macOS, points de montage sous Linux.
fn drives() -> Vec<Place> {
    let folders: Vec<Folder> = if cfg!(windows) {
        ('C'..='Z')
            .map(|letter| Folder {
                name: format!("{letter}:"),
                path: PathBuf::from(format!("{letter}:\\")),
            })
            .filter(|drive| drive.path.is_dir())
            .collect()
    } else if cfg!(target_os = "macos") {
        sub_folders(Path::new("/Volumes")).unwrap_or_default()
    } else {
        let user = std::env::var("USER").unwrap_or_default();
        let mut parents = vec![PathBuf::from("/mnt")];
        if !user.is_empty() {
            parents.push(Path::new("/run/media").join(&user));
            parents.push(Path::new("/media").join(&user));
        }
        parents
            .iter()
            .flat_map(|parent| sub_folders(parent).unwrap_or_default())
            .collect()
    };
    folders
        .into_iter()
        .map(|Folder { name, path }| Place {
            kind: PlaceKind::Drive,
            name,
            path,
        })
        .collect()
}

/// Exécute hors du fil principal un accès au disque, qui peut être lent (disque réseau).
async fn on_disk<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| "Impossible d'ouvrir ce dossier.".to_string())?
}

/// Sous-dossiers de `path`. Sans chemin : la musique de l'utilisateur, sinon son dossier personnel.
#[tauri::command]
pub async fn list_folders(app: AppHandle, path: Option<String>) -> Result<FolderListing, String> {
    let home = app.path().home_dir().ok();
    let music = app.path().audio_dir().ok();
    on_disk(move || {
        let home = home.as_deref();
        if let Some(path) = path {
            return read_folder(&path, home);
        }
        music
            .as_deref()
            .and_then(Path::to_str)
            .and_then(|music| read_folder(music, home).ok())
            .map_or_else(|| read_folder("~", home), Ok)
    })
    .await
}

/// Raccourcis de la fenêtre de choix de dossier : dossiers habituels, puis disques branchés.
#[tauri::command]
pub async fn list_places(app: AppHandle) -> Result<Vec<Place>, String> {
    let paths = app.path();
    let usual = [
        (PlaceKind::Home, paths.home_dir()),
        (PlaceKind::Music, paths.audio_dir()),
        (PlaceKind::Downloads, paths.download_dir()),
        (PlaceKind::Documents, paths.document_dir()),
        (PlaceKind::Desktop, paths.desktop_dir()),
    ];
    on_disk(move || {
        let mut places: Vec<Place> = Vec::new();
        for (kind, path) in usual {
            let Ok(path) = path else { continue };
            // Sans dossier « Musique » déclaré, Linux peut renvoyer le dossier personnel.
            if path.is_dir() && places.iter().all(|place| place.path != path) {
                places.push(Place {
                    kind,
                    name: String::new(),
                    path,
                });
            }
        }
        places.extend(drives());
        Ok(places)
    })
    .await
}

#[tauri::command]
pub async fn create_folder(parent: String, name: String) -> Result<PathBuf, String> {
    on_disk(move || make_folder(&parent, &name)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("yms-folders-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("dossier de test");
        dir
    }

    fn names(listing: &FolderListing) -> Vec<&str> {
        listing.folders.iter().map(|f| f.name.as_str()).collect()
    }

    #[test]
    fn lists_visible_folders_only_in_alphabetical_order() {
        let dir = temp_dir();
        for name in ["zouk", "Ambient", "bebop"] {
            fs::create_dir(dir.join(name)).expect("sous-dossier");
        }
        #[cfg(not(windows))]
        fs::create_dir(dir.join(".secret")).expect("dossier caché");
        fs::write(dir.join("morceau.flac"), b"x").expect("fichier");

        let listing = read_folder(dir.to_str().expect("chemin"), None).expect("liste");
        assert_eq!(names(&listing), ["Ambient", "bebop", "zouk"]);
        assert_eq!(listing.parent.as_deref(), dir.parent());
        assert!(!listing.truncated);
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn follows_links_to_folders_and_ignores_the_others() {
        let dir = temp_dir();
        fs::create_dir(dir.join("cible")).expect("cible");
        std::os::unix::fs::symlink(dir.join("cible"), dir.join("lien")).expect("lien");
        std::os::unix::fs::symlink(dir.join("absent"), dir.join("mort")).expect("lien mort");

        let listing = read_folder(dir.to_str().expect("chemin"), None).expect("liste");
        assert_eq!(names(&listing), ["cible", "lien"]);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn understands_typed_paths() {
        let dir = temp_dir();
        fs::create_dir(dir.join("a")).expect("sous-dossier");
        let typed = format!(" {}/a/.. ", dir.display());
        assert_eq!(read_folder(&typed, None).expect("liste").path, dir);
        assert_eq!(read_folder("~/a", Some(&dir)).expect("liste").path, dir.join("a"));
        assert!(read_folder("a", Some(&dir)).is_err());
        assert!(read_folder("", Some(&dir)).is_err());
        assert_eq!(
            read_folder("~/absent", Some(&dir)).expect_err("absent"),
            "Dossier introuvable."
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn creates_a_folder_only_inside_the_current_one() {
        let dir = temp_dir();
        let parent = dir.to_str().expect("chemin");
        let created = make_folder(parent, " Soirée ").expect("création");
        assert_eq!(created, dir.join("Soirée"));
        assert!(created.is_dir());
        assert_eq!(
            make_folder(parent, "Soirée").expect_err("doublon"),
            "Ce nom est déjà pris."
        );
        for name in ["", "..", "a/b", "a\\b", "/tmp", "C:x", ".caché"] {
            assert!(make_folder(parent, name).is_err(), "{name:?} accepté");
        }
        let _ = fs::remove_dir_all(dir);
    }
}
