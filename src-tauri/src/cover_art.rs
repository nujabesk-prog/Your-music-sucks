//! Extraction, validation stricte par magic bytes et cache confiné des pochettes intégrées.
//!
//! Utilise `symphonia` (déjà présent avec `features = ["all"]`) pour lire les images intégrées
//! des fichiers locaux FLAC, MP3, OGG/Opus, M4A et WAV sans dépendance supplémentaire.

use std::fs::{self, File};
use std::io::Cursor;
use std::path::{Component, Path, PathBuf};

use anyhow::{anyhow, Context, Result};
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::{Limit, MetadataOptions, StandardVisualKey, Visual};
use symphonia::core::probe::Hint;
use uuid::Uuid;

/// Taille maximale stricte d'une pochette intégrée ou téléchargée : 5 Mo.
pub const MAX_COVER_SIZE_BYTES: usize = 5 * 1024 * 1024;

/// Extensions de pochette strictement autorisées.
pub const ALLOWED_COVER_EXTENSIONS: &[&str] = &["jpg", "png", "webp"];

/// Format d'image validé exclusivement par signature d'octets (*magic bytes*).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoverFormat {
    Jpeg,
    Png,
    Webp,
}

impl CoverFormat {
    /// Extension normalisée forcée selon la signature réelle des octets.
    pub const fn ext(self) -> &'static str {
        match self {
            Self::Jpeg => "jpg",
            Self::Png => "png",
            Self::Webp => "webp",
        }
    }

    /// Type MIME strict correspondant au format validé.
    pub const fn mime(self) -> &'static str {
        match self {
            Self::Jpeg => "image/jpeg",
            Self::Png => "image/png",
            Self::Webp => "image/webp",
        }
    }
}

/// Pochette validée prête à être stockée dans le cache confiné.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedCover {
    pub format: CoverFormat,
    pub bytes: Vec<u8>,
}

/// Détecte le format d'image uniquement à partir des *magic bytes* et applique le plafond de 5 Mo.
///
/// Rejette explicitement les buffers vides, les fichiers > 5 Mo, SVG, XML, HTML, GIF et tout
/// format inconnu. Ne fait jamais confiance au MIME ou à l'extension déclarés dans les tags.
pub fn detect_cover_format(bytes: &[u8]) -> Option<CoverFormat> {
    if bytes.is_empty() || bytes.len() > MAX_COVER_SIZE_BYTES {
        return None;
    }

    // JPEG : FF D8 FF
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return Some(CoverFormat::Jpeg);
    }

    // PNG : 89 50 4E 47 0D 0A 1A 0A
    if bytes.len() >= 8 && bytes[..8] == [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A] {
        return Some(CoverFormat::Png);
    }

    // WebP : RIFF (0..4) + WEBP (8..12)
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some(CoverFormat::Webp);
    }

    None
}

/// Valide des octets bruts de pochette (taille + magic bytes).
pub fn validate_cover_bytes(bytes: Vec<u8>) -> Option<ValidatedCover> {
    let format = detect_cover_format(&bytes)?;
    Some(ValidatedCover { format, bytes })
}

/// Valide et normalise une extension de pochette (`jpg`, `png`, `webp` uniquement).
pub fn sanitize_cover_ext(raw: &str) -> Result<&'static str> {
    if raw.is_empty()
        || raw.len() > 4
        || raw.contains('/')
        || raw.contains('\\')
        || raw.contains("..")
        || raw.contains('\0')
        || raw
            .chars()
            .any(|c| c.is_whitespace() || !c.is_ascii_alphanumeric())
    {
        return Err(anyhow!("Extension d'image invalide."));
    }

    let lower = raw.to_ascii_lowercase();
    ALLOWED_COVER_EXTENSIONS
        .iter()
        .copied()
        .find(|&ext| ext == lower)
        .ok_or_else(|| anyhow!("Extension d'image non prise en charge."))
}

/// Construit un chemin sûr strictement confiné dans `covers_dir` pour une pochette.
pub fn build_safe_cover_path(
    covers_dir: &Path,
    track_id: Uuid,
    cover_ext: Option<&str>,
) -> Result<PathBuf> {
    let ext = cover_ext
        .ok_or_else(|| anyhow!("Extension d'image manquante."))
        .and_then(sanitize_cover_ext)?;
    let file_name = format!("{track_id}.{ext}");
    let rel = Path::new(&file_name);
    let mut components = rel.components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => {}
        _ => return Err(anyhow!("Nom de fichier image invalide.")),
    }
    let dest = covers_dir.join(rel);
    if dest.parent() != Some(covers_dir) {
        return Err(anyhow!("Chemin d'image hors du dossier cache."));
    }
    Ok(dest)
}

/// Extrait et valide la pochette intégrée d'un fichier audio **local uniquement**.
///
/// Privilégie la pochette avant (`FrontCover`) si plusieurs images sont présentes.
/// Retourne `Ok(None)` si aucune image valide n'est trouvée, sans jamais bloquer la lecture.
pub fn extract_embedded_cover(path: &Path) -> Result<Option<ValidatedCover>> {
    if !path.is_file() {
        return Ok(None);
    }

    let file = match File::open(path) {
        Ok(f) => f,
        Err(_) => return Ok(None),
    };
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase());

    extract_embedded_cover_from_source(Box::new(file), ext.as_deref())
}

/// Variante en mémoire utile pour les tests unitaires sur buffers minimaux.
pub fn extract_embedded_cover_from_bytes(
    data: Vec<u8>,
    ext_hint: Option<&str>,
) -> Result<Option<ValidatedCover>> {
    extract_embedded_cover_from_source(Box::new(Cursor::new(data)), ext_hint)
}

fn extract_embedded_cover_from_source(
    source: Box<dyn MediaSource>,
    ext_hint: Option<&str>,
) -> Result<Option<ValidatedCover>> {
    let mut hint = Hint::new();
    if let Some(ext) = ext_hint {
        hint.with_extension(ext);
    }

    let mss = MediaSourceStream::new(source, Default::default());
    let meta_opts = MetadataOptions {
        limit_visual_bytes: Limit::Maximum(MAX_COVER_SIZE_BYTES + 1),
        ..MetadataOptions::default()
    };

    let mut probed = match symphonia::default::get_probe().format(
        &hint,
        mss,
        &FormatOptions::default(),
        &meta_opts,
    ) {
        Ok(p) => p,
        Err(_) => return Ok(None),
    };

    let mut candidates: Vec<Visual> = Vec::new();

    if let Some(meta) = probed.metadata.get() {
        if let Some(rev) = meta.current() {
            candidates.extend(rev.visuals().iter().cloned());
        }
    }
    if let Some(rev) = probed.format.metadata().current() {
        candidates.extend(rev.visuals().iter().cloned());
    }

    Ok(select_best_validated_cover(candidates))
}

fn select_best_validated_cover(candidates: Vec<Visual>) -> Option<ValidatedCover> {
    let mut fallback: Option<ValidatedCover> = None;

    for visual in candidates {
        let is_front = visual.usage == Some(StandardVisualKey::FrontCover);
        let Some(validated) = validate_cover_bytes(visual.data.into_vec()) else {
            continue;
        };
        if is_front {
            return Some(validated);
        }
        if fallback.is_none() {
            fallback = Some(validated);
        }
    }

    fallback
}

/// Stocke une pochette validée dans le dossier cache confiné avec un nom généré localement
/// (`{track_id}.{ext}`), via écriture atomique, et vérifie le confinement canonique.
pub fn store_validated_cover(
    covers_dir: &Path,
    track_id: Uuid,
    cover: &ValidatedCover,
) -> Result<PathBuf> {
    let detected = detect_cover_format(&cover.bytes)
        .ok_or_else(|| anyhow!("Image invalide ou trop volumineuse."))?;
    if detected != cover.format {
        return Err(anyhow!("Format d'image incohérent."));
    }

    fs::create_dir_all(covers_dir)
        .with_context(|| format!("Création dossier cache images échouée: {}", covers_dir.display()))?;
    let canonical_dir = fs::canonicalize(covers_dir)
        .with_context(|| format!("Canonicalisation échouée: {}", covers_dir.display()))?;

    let dest = build_safe_cover_path(&canonical_dir, track_id, Some(detected.ext()))?;
    let tmp_name = format!(".{track_id}.{}.tmp", Uuid::new_v4().simple());
    let tmp_path = canonical_dir.join(tmp_name);

    fs::write(&tmp_path, &cover.bytes)
        .with_context(|| format!("Écriture temporaire image échouée: {}", tmp_path.display()))?;

    if let Err(err) = fs::rename(&tmp_path, &dest) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err)
            .with_context(|| format!("Renommage atomique image échoué: {}", dest.display()));
    }

    let canonical_dest = fs::canonicalize(&dest)
        .with_context(|| format!("Canonicalisation image échouée: {}", dest.display()))?;
    if !canonical_dest.is_file() || !canonical_dest.starts_with(&canonical_dir) {
        let _ = fs::remove_file(&dest);
        return Err(anyhow!("Chemin d'image hors du dossier confiné."));
    }

    Ok(canonical_dest)
}

/// Lit et re-valide une pochette depuis le dossier cache confiné (vérification canonique,
/// taille <= 5 Mo et magic bytes).
pub fn read_validated_cover(covers_dir: &Path, cover_path: &Path) -> Result<ValidatedCover> {
    if !covers_dir.exists() {
        return Err(anyhow!("Dossier cache images introuvable."));
    }

    let canonical_dir = fs::canonicalize(covers_dir)
        .with_context(|| format!("Canonicalisation cache échouée: {}", covers_dir.display()))?;
    let canonical_file = fs::canonicalize(cover_path)
        .with_context(|| format!("Canonicalisation image échouée: {}", cover_path.display()))?;

    if !canonical_file.is_file() || !canonical_file.starts_with(&canonical_dir) {
        return Err(anyhow!("Accès image refusé hors du dossier cache."));
    }

    let meta = fs::metadata(&canonical_file)?;
    if meta.len() > MAX_COVER_SIZE_BYTES as u64 {
        return Err(anyhow!("Image trop volumineuse."));
    }

    let bytes = fs::read(&canonical_file)?;
    validate_cover_bytes(bytes).ok_or_else(|| anyhow!("Signature d'image invalide."))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal_jpeg() -> Vec<u8> {
        vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0x00]
    }

    fn minimal_png() -> Vec<u8> {
        vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D]
    }

    fn minimal_webp() -> Vec<u8> {
        let mut buf = Vec::new();
        buf.extend_from_slice(b"RIFF");
        buf.extend_from_slice(&[0x24, 0x00, 0x00, 0x00]);
        buf.extend_from_slice(b"WEBP");
        buf.extend_from_slice(b"VP8 ");
        buf
    }

    fn minimal_wav_without_tags() -> Vec<u8> {
        let sample_rate: u32 = 44_100;
        let channels: u16 = 1;
        let bits_per_sample: u16 = 16;
        let num_samples: u32 = 64;
        let data_size = num_samples * u32::from(channels) * u32::from(bits_per_sample / 8);
        let byte_rate = sample_rate * u32::from(channels) * u32::from(bits_per_sample / 8);
        let block_align = channels * (bits_per_sample / 8);
        let riff_size = 36 + data_size;

        let mut wav = Vec::with_capacity((44 + data_size) as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&riff_size.to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&channels.to_le_bytes());
        wav.extend_from_slice(&sample_rate.to_le_bytes());
        wav.extend_from_slice(&byte_rate.to_le_bytes());
        wav.extend_from_slice(&block_align.to_le_bytes());
        wav.extend_from_slice(&bits_per_sample.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_size.to_le_bytes());
        wav.resize(wav.len() + data_size as usize, 0);
        wav
    }

    #[test]
    fn detect_cover_format_accepts_real_jpeg_png_webp_with_forced_extension() {
        let jpg = detect_cover_format(&minimal_jpeg()).expect("valid jpeg");
        assert_eq!(jpg, CoverFormat::Jpeg);
        assert_eq!(jpg.ext(), "jpg");
        assert_eq!(jpg.mime(), "image/jpeg");

        let png = detect_cover_format(&minimal_png()).expect("valid png");
        assert_eq!(png, CoverFormat::Png);
        assert_eq!(png.ext(), "png");
        assert_eq!(png.mime(), "image/png");

        let webp = detect_cover_format(&minimal_webp()).expect("valid webp");
        assert_eq!(webp, CoverFormat::Webp);
        assert_eq!(webp.ext(), "webp");
        assert_eq!(webp.mime(), "image/webp");
    }

    #[test]
    fn detect_cover_format_rejects_svg_html_gif_text_empty_and_oversized() {
        assert_eq!(detect_cover_format(b""), None);
        assert_eq!(
            detect_cover_format(b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>"),
            None
        );
        assert_eq!(
            detect_cover_format(b"<?xml version=\"1.0\"?><svg></svg>"),
            None
        );
        assert_eq!(detect_cover_format(b"<!DOCTYPE html><html></html>"), None);
        assert_eq!(detect_cover_format(b"GIF89a\x01\x00\x01\x00"), None);
        assert_eq!(detect_cover_format(b"RIFF\x24\x00\x00\x00WAVEfmt "), None);
        assert_eq!(detect_cover_format(b"just arbitrary text"), None);

        // Buffer > MAX_COVER_SIZE_BYTES rejeté même avec une signature JPEG valide
        let mut oversized = minimal_jpeg();
        oversized.resize(MAX_COVER_SIZE_BYTES + 1, 0x00);
        assert_eq!(detect_cover_format(&oversized), None);
    }

    #[test]
    fn select_best_validated_cover_ignores_spoofed_mime_and_prefers_front_cover() {
        // Visuel étiqueté image/png mais contenant un SVG -> rejeté
        let spoofed_svg = Visual {
            media_type: "image/png".to_string(),
            dimensions: None,
            bits_per_pixel: None,
            color_mode: None,
            usage: Some(StandardVisualKey::FrontCover),
            tags: Vec::new(),
            data: b"<svg><script>alert(1)</script></svg>".to_vec().into_boxed_slice(),
        };
        assert!(select_best_validated_cover(vec![spoofed_svg.clone()]).is_none());

        // Avec un BackCover PNG valide et un FrontCover WebP valide, le FrontCover gagne
        let back_png = Visual {
            media_type: "image/jpeg".to_string(), // MIME volontairement faux
            dimensions: None,
            bits_per_pixel: None,
            color_mode: None,
            usage: Some(StandardVisualKey::BackCover),
            tags: Vec::new(),
            data: minimal_png().into_boxed_slice(),
        };
        let front_webp = Visual {
            media_type: "application/octet-stream".to_string(),
            dimensions: None,
            bits_per_pixel: None,
            color_mode: None,
            usage: Some(StandardVisualKey::FrontCover),
            tags: Vec::new(),
            data: minimal_webp().into_boxed_slice(),
        };

        let chosen =
            select_best_validated_cover(vec![spoofed_svg, back_png, front_webp]).expect("cover");
        assert_eq!(chosen.format, CoverFormat::Webp);
    }

    #[test]
    fn sanitize_cover_ext_accepts_only_jpg_png_webp() {
        assert_eq!(sanitize_cover_ext("jpg").ok(), Some("jpg"));
        assert_eq!(sanitize_cover_ext("JPG").ok(), Some("jpg"));
        assert_eq!(sanitize_cover_ext("png").ok(), Some("png"));
        assert_eq!(sanitize_cover_ext("webp").ok(), Some("webp"));

        let invalid = [
            "svg",
            "gif",
            "jpeg",
            "../../x",
            "jpg/../../a",
            "mp3",
            "",
            "png\0",
            "png ",
            "../png",
            r"a\b",
        ];
        for bad in invalid {
            assert!(
                sanitize_cover_ext(bad).is_err(),
                "cover_ext '{bad}' aurait dû être rejeté"
            );
        }
    }

    #[test]
    fn minimal_wav_without_tags_returns_ok_none() {
        let wav = minimal_wav_without_tags();
        let res = extract_embedded_cover_from_bytes(wav, Some("wav"))
            .expect("WAV minimal sans tags ne doit pas échouer");
        assert!(res.is_none());
    }

    #[test]
    fn store_and_read_validated_cover_enforces_canonical_confinement() {
        let root = std::env::temp_dir().join(format!("los-rodillos-covers-{}", Uuid::new_v4()));
        let covers_dir = root.join("covers-cache");
        let outside_file = root.join("outside.png");
        fs::create_dir_all(&root).expect("create root");
        fs::write(&outside_file, minimal_png()).expect("write outside");

        let track_id = Uuid::new_v4();
        let cover = validate_cover_bytes(minimal_png()).expect("valid png");
        let stored = store_validated_cover(&covers_dir, track_id, &cover).expect("store cover");
        assert!(stored.is_file());
        assert_eq!(
            stored.file_name().and_then(|n| n.to_str()),
            Some(format!("{track_id}.png").as_str())
        );

        let loaded = read_validated_cover(&covers_dir, &stored).expect("read cover");
        assert_eq!(loaded.format, CoverFormat::Png);
        assert_eq!(loaded.bytes, minimal_png());

        // Tentative de lecture hors du dossier confiné -> refusée
        assert!(read_validated_cover(&covers_dir, &outside_file).is_err());

        let _ = fs::remove_dir_all(&root);
    }
}
