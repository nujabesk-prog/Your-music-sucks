//! Enregistrement d'un morceau, ou de la liste des morceaux joués, dans le dossier choisi
//! par l'utilisateur, sous un nom lisible.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context, Result};

use crate::p2p::sanitize_audio_ext;

/// Longueur maximale du nom sans extension (les systèmes de fichiers acceptent 255 octets).
const MAX_STEM_BYTES: usize = 180;
/// Nombre maximal de variantes « Titre (2) », « Titre (3) »…
const MAX_NAME_VARIANTS: u32 = 99;

/// Construit « Artiste - Titre » en retirant ce qu'un système de fichiers refuse.
/// Le titre et l'artiste viennent d'un autre membre : ils ne doivent jamais former un chemin.
fn safe_stem(artist: &str, title: &str) -> String {
    let raw = match (artist.trim(), title.trim()) {
        ("", title) => title.to_string(),
        (artist, "") => artist.to_string(),
        (artist, title) => format!("{artist} - {title}"),
    };
    let cleaned: String = raw
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let mut stem = cleaned.trim_start_matches(['.', ' ']).to_string();
    let mut end = stem.len().min(MAX_STEM_BYTES);
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    stem.truncate(end);
    // Windows ignore les points et espaces finaux.
    stem.truncate(stem.trim_end_matches(['.', ' ']).len());
    if stem.is_empty() {
        return "Morceau".to_string();
    }
    if is_windows_reserved(&stem) {
        return format!("_{stem}");
    }
    stem
}

/// Noms de périphériques interdits par Windows, même suivis d'une extension.
fn is_windows_reserved(stem: &str) -> bool {
    let base = stem.split('.').next().unwrap_or_default().trim_end();
    let base = base.to_ascii_uppercase();
    matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || base
            .strip_prefix("COM")
            .or_else(|| base.strip_prefix("LPT"))
            .is_some_and(|n| n.len() == 1 && n.chars().all(|c| c.is_ascii_digit()))
}

fn same_content(a: &Path, b: &Path) -> io::Result<bool> {
    let (mut a, mut b) = (File::open(a)?, File::open(b)?);
    let len = a.metadata()?.len();
    if len != b.metadata()?.len() {
        return Ok(false);
    }
    let (mut buf_a, mut buf_b) = (vec![0u8; 64 * 1024], vec![0u8; 64 * 1024]);
    let mut left = len;
    while left > 0 {
        let n = left.min(buf_a.len() as u64) as usize;
        a.read_exact(&mut buf_a[..n])?;
        b.read_exact(&mut buf_b[..n])?;
        if buf_a[..n] != buf_b[..n] {
            return Ok(false);
        }
        left -= n as u64;
    }
    Ok(true)
}

/// Crée « stem.ext » dans `folder`, ou « stem (2).ext » si le nom est pris, et le remplit avec
/// `write`. Un fichier déjà là que `is_same` reconnaît est gardé, et son chemin retourné.
fn create_without_overwriting(
    folder: &Path,
    stem: &str,
    ext: &str,
    is_same: impl Fn(&Path) -> io::Result<bool>,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> Result<PathBuf> {
    for n in 1..=MAX_NAME_VARIANTS {
        let name = if n == 1 {
            format!("{stem}.{ext}")
        } else {
            format!("{stem} ({n}).{ext}")
        };
        let dest = folder.join(name);
        let mut output = match File::create_new(&dest) {
            Ok(file) => file,
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                if is_same(&dest).unwrap_or(false) {
                    return Ok(dest);
                }
                continue;
            }
            Err(err) => {
                return Err(err).with_context(|| format!("Création de {} échouée", dest.display()));
            }
        };
        if let Err(err) = write(&mut output) {
            drop(output);
            let _ = fs::remove_file(&dest);
            return Err(err).with_context(|| format!("Copie vers {} échouée", dest.display()));
        }
        return Ok(dest);
    }
    Err(anyhow!("Trop de fichiers portent déjà ce nom."))
}

/// Copie `source` dans `folder` sans jamais écraser un fichier existant.
/// Si le même morceau y est déjà, retourne simplement son chemin.
pub fn save_track_file(source: &Path, folder: &Path, artist: &str, title: &str) -> Result<PathBuf> {
    let ext = source
        .extension()
        .and_then(|e| e.to_str())
        .ok_or_else(|| anyhow!("Extension audio manquante."))
        .and_then(sanitize_audio_ext)?;
    let stem = safe_stem(artist, title);
    let mut input = File::open(source).context("Morceau introuvable dans le cache")?;
    create_without_overwriting(
        folder,
        &stem,
        ext,
        |existing| same_content(source, existing),
        |output| io::copy(&mut input, output).map(|_| ()),
    )
}

/// Formats de la liste des morceaux joués.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ListFormat {
    Txt,
    Json,
}

/// Enregistre la liste des morceaux joués dans « 2026-12-23 - Salon.txt » (ou `.json`).
/// Le nom du salon vient de l'hôte : il ne doit jamais former un chemin.
pub fn save_track_list(
    folder: &Path,
    date: &str,
    room: &str,
    format: ListFormat,
    text: &str,
) -> Result<PathBuf> {
    create_without_overwriting(
        folder,
        &safe_stem(date, room),
        match format {
            ListFormat::Txt => "txt",
            ListFormat::Json => "json",
        },
        |existing| Ok(fs::read(existing)? == text.as_bytes()),
        |output| output.write_all(text.as_bytes()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stem_is_readable_and_never_a_path() {
        assert_eq!(safe_stem("Daft Punk", "Veridis Quo"), "Daft Punk - Veridis Quo");
        assert_eq!(safe_stem("AC/DC", "T.N.T."), "AC_DC - T.N.T");
        assert_eq!(safe_stem("", "../../etc/passwd"), "_.._etc_passwd");
        assert_eq!(safe_stem("C:\\Windows", "a\0b"), "C__Windows - a_b");
        assert_eq!(safe_stem("", "con"), "_con");
        assert_eq!(safe_stem(" ", ".."), "Morceau");
        assert!(safe_stem("é", &"é".repeat(500)).len() <= MAX_STEM_BYTES);
    }

    #[test]
    fn saving_never_overwrites_and_does_not_duplicate_the_same_track() {
        let root = std::env::temp_dir().join(format!("rodillos-save-{}", uuid::Uuid::new_v4()));
        let folder = root.join("Musique");
        fs::create_dir_all(&folder).expect("dossier");
        let (first, second) = (root.join("a.flac"), root.join("b.flac"));
        fs::write(&first, b"premier").expect("source");
        fs::write(&second, b"deuxieme").expect("source");

        let saved = save_track_file(&first, &folder, "Air", "Alone").expect("copie");
        assert_eq!(saved, folder.join("Air - Alone.flac"));
        let again = save_track_file(&first, &folder, "Air", "Alone").expect("déjà là");
        assert_eq!(again, saved);
        let other = save_track_file(&second, &folder, "Air", "Alone").expect("autre version");
        assert_eq!(other, folder.join("Air - Alone (2).flac"));
        assert_eq!(fs::read(&saved).expect("lecture"), b"premier");
        assert_eq!(fs::read(&other).expect("lecture"), b"deuxieme");

        let fake = root.join("c.exe");
        fs::write(&fake, b"x").expect("source");
        assert!(save_track_file(&fake, &folder, "Air", "Alone").is_err());
        assert!(save_track_file(&first, &root.join("absent"), "Air", "Alone").is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn track_list_stays_in_the_folder_and_keeps_earlier_exports() {
        let folder = std::env::temp_dir().join(format!("rodillos-list-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&folder).expect("dossier");
        let save_as = |format, text| {
            save_track_list(&folder, "2026-12-23", "../Noël", format, text).expect("liste")
        };
        let save = |text| save_as(ListFormat::Txt, text);

        let first = save("1. Alone");
        assert_eq!(first, folder.join("2026-12-23 - .._Noël.txt"));
        assert_eq!(save("1. Alone"), first);
        assert_eq!(save("2. Suite"), folder.join("2026-12-23 - .._Noël (2).txt"));
        assert_eq!(fs::read_to_string(&first).expect("lecture"), "1. Alone");
        let json = save_as(ListFormat::Json, "{}");
        assert_eq!(json, folder.join("2026-12-23 - .._Noël.json"));
        let _ = fs::remove_dir_all(&folder);
    }
}
