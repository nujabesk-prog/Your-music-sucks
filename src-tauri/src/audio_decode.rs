//! Décodage audio natif (`symphonia`) et rééchantillonnage (`rubato`).
//!
//! Tourne exclusivement hors du thread temps réel `cpal` (probing + thread de décodage dédié).

use std::fs::File;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use ringbuf::traits::{Observer, Producer};
use ringbuf::HeapProd;
use rubato::{
    Resampler, SincFixedIn, SincInterpolationParameters, SincInterpolationType, WindowFunction,
};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{
    CodecRegistry, DecoderOptions, CODEC_TYPE_AAC, CODEC_TYPE_ALAC, CODEC_TYPE_FLAC,
    CODEC_TYPE_MP3, CODEC_TYPE_OPUS, CODEC_TYPE_PCM_ALAW, CODEC_TYPE_PCM_F32BE,
    CODEC_TYPE_PCM_F32LE, CODEC_TYPE_PCM_F64BE, CODEC_TYPE_PCM_F64LE, CODEC_TYPE_PCM_MULAW,
    CODEC_TYPE_PCM_S16BE, CODEC_TYPE_PCM_S16LE, CODEC_TYPE_PCM_S24BE, CODEC_TYPE_PCM_S24LE,
    CODEC_TYPE_PCM_S32BE, CODEC_TYPE_PCM_S32LE, CODEC_TYPE_PCM_U8, CODEC_TYPE_VORBIS,
};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::{MetadataOptions, StandardTagKey};
use symphonia::core::probe::Hint;
use symphonia::core::units::{Time, TimeBase};

use crate::incoming::IncomingFile;
use crate::room::{AudioFormat, AudioQuality};
use crate::song_names::Song;

/// Métadonnées réelles extraites d'un fichier audio via `symphonia`.
#[derive(Debug, Clone)]
pub struct ProbedAudioMetadata {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    /// Vrai si le titre et l'artiste viennent des étiquettes du fichier.
    pub tagged: bool,
    pub duration_ms: u64,
    pub quality: AudioQuality,
    pub file_ext: Option<String>,
}

/// Commandes envoyées au thread de décodage dédié.
#[derive(Debug)]
pub enum DecodeControl {
    /// Déplacement vers `position_ms`, acquitté via `DecodeSignals::seek_done = seq`.
    Seek { position_ms: u64, seq: u64 },
    Stop,
}

/// Signaux lock-free entre le moteur, le thread de décodage et le callback `cpal` d'un pipeline.
///
/// Un seek se déroule en trois temps : le moteur incrémente `seek_requested` (le callback se tait),
/// le décodeur se repositionne, publie dans `flush_to` le nombre total d'échantillons produits
/// avant le seek, puis acquitte via `seek_done`. Le callback jette alors tout l'ancien son.
#[derive(Debug, Default)]
pub struct DecodeSignals {
    pub seek_requested: AtomicU64,
    pub seek_done: AtomicU64,
    pub flush_to: AtomicU64,
    /// Tous les échantillons du morceau ont été poussés dans le ringbuf.
    pub finished: AtomicBool,
    /// Direct seulement : le callback se tait le temps de faire une réserve de son.
    pub buffering: AtomicBool,
    /// La sortie son a commencé à demander des échantillons.
    pub output_started: AtomicBool,
}

#[derive(Debug, Clone, Copy)]
struct PendingSeek {
    position_ms: u64,
    seq: u64,
}

fn detect_audio_format(codec: symphonia::core::codecs::CodecType, ext: Option<&str>) -> AudioFormat {
    let ext_lower = ext.map(|e| e.to_ascii_lowercase());
    match codec {
        CODEC_TYPE_FLAC => AudioFormat::Flac,
        CODEC_TYPE_ALAC => AudioFormat::Alac,
        CODEC_TYPE_MP3 => AudioFormat::Mp3,
        CODEC_TYPE_VORBIS => AudioFormat::OggVorbis,
        CODEC_TYPE_OPUS => AudioFormat::Opus,
        CODEC_TYPE_AAC => AudioFormat::Aac,
        CODEC_TYPE_PCM_S16LE
        | CODEC_TYPE_PCM_S16BE
        | CODEC_TYPE_PCM_S24LE
        | CODEC_TYPE_PCM_S24BE
        | CODEC_TYPE_PCM_S32LE
        | CODEC_TYPE_PCM_S32BE
        | CODEC_TYPE_PCM_F32LE
        | CODEC_TYPE_PCM_F32BE
        | CODEC_TYPE_PCM_F64LE
        | CODEC_TYPE_PCM_F64BE
        | CODEC_TYPE_PCM_U8
        | CODEC_TYPE_PCM_ALAW
        | CODEC_TYPE_PCM_MULAW => match ext_lower.as_deref() {
            Some("aiff" | "aif" | "aifc") => AudioFormat::Aiff,
            _ => AudioFormat::Wav,
        },
        _ => match ext_lower.as_deref() {
            Some("flac") => AudioFormat::Flac,
            Some("wav") => AudioFormat::Wav,
            Some("aiff" | "aif") => AudioFormat::Aiff,
            Some("alac") => AudioFormat::Alac,
            Some("mp3") => AudioFormat::Mp3,
            Some("ogg" | "oga") => AudioFormat::OggVorbis,
            Some("opus") => AudioFormat::Opus,
            Some("aac" | "m4a") => AudioFormat::Aac,
            _ => AudioFormat::Unknown,
        },
    }
}

/// Ouvre un fichier audio avec `symphonia` et extrait ses vraies métadonnées techniques et tags.
pub fn probe_audio_metadata(path: &Path) -> Result<ProbedAudioMetadata> {
    let file = File::open(path).with_context(|| format!("Impossible d'ouvrir {}", path.display()))?;
    let file_len = file.metadata().map(|m| m.len()).unwrap_or(0);
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase());

    let mut hint = Hint::new();
    if let Some(ref e) = ext {
        hint.with_extension(e);
    }

    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|e| anyhow!("Format audio non reconnu ({}): {e}", path.display()))?;

    let mut title: Option<String> = None;
    let mut artist: Option<String> = None;
    let mut album: Option<String> = None;

    if let Some(meta) = probed.metadata.get() {
        if let Some(rev) = meta.current() {
            for tag in rev.tags() {
                match tag.std_key {
                    Some(StandardTagKey::TrackTitle) if title.is_none() => {
                        title = Some(tag.value.to_string());
                    }
                    Some(StandardTagKey::Artist) if artist.is_none() => {
                        artist = Some(tag.value.to_string());
                    }
                    Some(StandardTagKey::Album) if album.is_none() => {
                        album = Some(tag.value.to_string());
                    }
                    _ => {}
                }
            }
        }
    }
    if let Some(rev) = probed.format.metadata().current() {
        for tag in rev.tags() {
            match tag.std_key {
                Some(StandardTagKey::TrackTitle) if title.is_none() => {
                    title = Some(tag.value.to_string());
                }
                Some(StandardTagKey::Artist) if artist.is_none() => {
                    artist = Some(tag.value.to_string());
                }
                Some(StandardTagKey::Album) if album.is_none() => {
                    album = Some(tag.value.to_string());
                }
                _ => {}
            }
        }
    }

    let track = probed
        .format
        .default_track()
        .ok_or_else(|| anyhow!("Aucune piste audio trouvée dans {}", path.display()))?;
    let params = &track.codec_params;

    let sample_rate_hz = params.sample_rate;
    let bit_depth = params.bits_per_sample.map(|b| b as u16);
    let duration_ms = match (params.n_frames, params.sample_rate) {
        (Some(frames), Some(sr)) if sr > 0 => (frames.saturating_mul(1000)) / u64::from(sr),
        _ => 0,
    };

    let bitrate_kbps = if duration_ms > 0 && file_len > 0 {
        Some(((file_len.saturating_mul(8)) / duration_ms) as u32)
    } else {
        None
    };

    let format = detect_audio_format(params.codec, ext.as_deref());
    let quality = AudioQuality::new(format, sample_rate_hz, bit_depth, bitrate_kbps);

    let fallback_title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Morceau sans titre")
        .to_string();

    let title = title.filter(|s| !s.trim().is_empty());
    let artist = artist.filter(|s| !s.trim().is_empty());

    Ok(ProbedAudioMetadata {
        tagged: title.is_some() && artist.is_some(),
        title: title.unwrap_or(fallback_title),
        artist: artist
            .unwrap_or_else(|| "Artiste inconnu".to_string()),
        album: album.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
        duration_ms,
        quality,
        file_ext: ext,
    })
}

impl ProbedAudioMetadata {
    /// Nom du morceau, seulement s'il vient des étiquettes du fichier et non de son nom.
    pub fn tagged_song(&self) -> Option<Song> {
        self.tagged.then(|| Song {
            artist: self.artist.clone(),
            title: self.title.clone(),
            album: self.album.clone(),
        })
    }
}

/// Convertit un bloc entrelacé `src` (`src_ch` canaux) en `dst_ch` canaux vers `out`.
pub fn remap_channels(src: &[f32], src_ch: usize, dst_ch: usize, out: &mut Vec<f32>) {
    out.clear();
    if src_ch == 0 || dst_ch == 0 {
        return;
    }
    let frames = src.len() / src_ch;
    out.reserve(frames * dst_ch);
    if src_ch == dst_ch {
        out.extend_from_slice(src);
        return;
    }
    for f in 0..frames {
        let base = f * src_ch;
        if src_ch == 1 {
            let mono = src[base];
            for _ in 0..dst_ch {
                out.push(mono);
            }
        } else if dst_ch == 1 {
            let mut sum = 0.0_f32;
            for c in 0..src_ch {
                sum += src[base + c];
            }
            out.push(sum / src_ch as f32);
        } else {
            for c in 0..dst_ch {
                out.push(src[base + (c % src_ch)]);
            }
        }
    }
}

/// Pousse des échantillons entrelacés dans le ringbuf lock-free en cédant poliment si plein.
fn push_interleaved(
    prod: &mut HeapProd<f32>,
    samples: &[f32],
    stop_flag: &AtomicBool,
    ctrl_rx: &std::sync::mpsc::Receiver<DecodeControl>,
    pending_seek: &mut Option<PendingSeek>,
    total_pushed: &mut u64,
) -> bool {
    let mut offset = 0;
    while offset < samples.len() {
        if stop_flag.load(Ordering::Relaxed) {
            return false;
        }
        if let Ok(cmd) = ctrl_rx.try_recv() {
            match cmd {
                DecodeControl::Stop => return false,
                DecodeControl::Seek { position_ms, seq } => {
                    *pending_seek = Some(PendingSeek { position_ms, seq });
                    return true;
                }
            }
        }
        let pushed = prod.push_slice(&samples[offset..]);
        offset += pushed;
        *total_pushed += pushed as u64;
        if offset < samples.len() {
            if prod.vacant_len() < 256 {
                thread::sleep(Duration::from_millis(2));
            }
        }
    }
    true
}

/// Attend la prochaine commande une fois le morceau terminé (ou illisible).
/// Retourne `None` si le thread doit s'arrêter.
fn wait_for_seek(ctrl_rx: &std::sync::mpsc::Receiver<DecodeControl>) -> Option<PendingSeek> {
    match ctrl_rx.recv() {
        Ok(DecodeControl::Seek { position_ms, seq }) => Some(PendingSeek { position_ms, seq }),
        Ok(DecodeControl::Stop) | Err(_) => None,
    }
}

/// Repositionne le lecteur et retourne le nombre de frames source à ignorer : `symphonia` se place
/// au début du paquet contenant la position, soit jusqu'à ~90 ms trop tôt en FLAC.
fn seek_reader(
    format: &mut dyn FormatReader,
    track_id: u32,
    time_base: Option<TimeBase>,
    src_sr: u32,
    position_ms: u64,
) -> usize {
    let time = Time::new(position_ms / 1000, (position_ms % 1000) as f64 / 1000.0);
    match format.seek(
        SeekMode::Accurate,
        SeekTo::Time {
            time,
            track_id: Some(track_id),
        },
    ) {
        Ok(seeked) => {
            let early_ts = seeked.required_ts.saturating_sub(seeked.actual_ts);
            match time_base {
                Some(tb) => {
                    let early = tb.calc_time(early_ts);
                    ((early.seconds as f64 + early.frac) * f64::from(src_sr)).round() as usize
                }
                None => early_ts as usize,
            }
        }
        Err(err) => {
            tracing::warn!("Seek symphonia échoué ({position_ms}ms): {err}");
            0
        }
    }
}

/// Rééchantillonneur de haute qualité, par blocs de `chunk_frames` échantillons par canal.
pub fn new_resampler(
    from_rate: u32,
    to_rate: u32,
    chunk_frames: usize,
    channels: usize,
) -> Result<SincFixedIn<f32>> {
    let params = SincInterpolationParameters {
        sinc_len: 128,
        f_cutoff: 0.95,
        interpolation: SincInterpolationType::Linear,
        oversampling_factor: 128,
        window: WindowFunction::BlackmanHarris2,
    };
    let ratio = f64::from(to_rate) / f64::from(from_rate);
    SincFixedIn::<f32>::new(ratio, 1.1, params, chunk_frames, channels)
        .map_err(|e| anyhow!("Initialisation resampler rubato échouée: {e}"))
}

/// Fichier ouvert pour le décodeur.
pub struct MediaInput {
    source: Box<dyn MediaSource>,
    ext: Option<String>,
    /// Fichier en cours de réception : à passer à vrai une fois l'en-tête lu.
    seekable: Option<Arc<AtomicBool>>,
}

impl MediaInput {
    pub fn file(path: &Path) -> Result<Self> {
        let file = File::open(path).with_context(|| format!("Ouverture audio {}", path.display()))?;
        Ok(Self {
            source: Box::new(file),
            ext: path.extension().and_then(|e| e.to_str()).map(str::to_string),
            seekable: None,
        })
    }

    pub fn incoming(file: &IncomingFile, stop: Arc<AtomicBool>) -> Self {
        let reader = file.open(stop);
        Self {
            seekable: Some(reader.seekable()),
            ext: Some(file.ext().to_string()),
            source: Box::new(reader),
        }
    }

    fn probe(self) -> Result<Box<dyn FormatReader>> {
        let mut hint = Hint::new();
        if let Some(ext) = &self.ext {
            hint.with_extension(ext);
        }
        let format = symphonia::default::get_probe()
            .format(
                &hint,
                MediaSourceStream::new(self.source, Default::default()),
                &FormatOptions::default(),
                &MetadataOptions::default(),
            )
            .map_err(|e| anyhow!("Format audio non reconnu : {e}"))?
            .format;
        if let Some(seekable) = self.seekable {
            seekable.store(true, Ordering::Relaxed);
        }
        Ok(format)
    }
}

/// Lance la boucle de décodage `symphonia` (+ rééchantillonnage `rubato` si nécessaire)
/// qui alimente le `HeapProd<f32>` consommé par le callback temps réel `cpal`.
pub fn run_decode_loop(
    input: MediaInput,
    target_sample_rate: u32,
    target_channels: usize,
    initial_position_ms: u64,
    mut prod: HeapProd<f32>,
    ctrl_rx: std::sync::mpsc::Receiver<DecodeControl>,
    stop_flag: Arc<AtomicBool>,
    signals: Arc<DecodeSignals>,
) -> Result<()> {
    let mut format = input.probe()?;
    let track = format
        .default_track()
        .ok_or_else(|| anyhow!("Aucune piste audio par défaut"))?;
    let track_id = track.id;
    let codec_params = track.codec_params.clone();
    let time_base = codec_params.time_base;
    let src_sr = codec_params.sample_rate.unwrap_or(target_sample_rate);
    let src_ch = codec_params.channels.map(|c| c.count()).unwrap_or(2).max(1);

    let codecs: &CodecRegistry = symphonia::default::get_codecs();
    let mut decoder = codecs
        .make(&codec_params, &DecoderOptions::default())
        .map_err(|e| anyhow!("Création décodeur symphonia échouée: {e}"))?;

    let mut skip_frames: usize = 0;
    if initial_position_ms > 0 {
        skip_frames = seek_reader(
            format.as_mut(),
            track_id,
            time_base,
            src_sr,
            initial_position_ms,
        );
    }

    let needs_resample = src_sr != target_sample_rate && src_sr > 0 && target_sample_rate > 0;
    let chunk_size: usize = 1024;
    let mut resampler = if needs_resample {
        Some(new_resampler(src_sr, target_sample_rate, chunk_size, target_channels)?)
    } else {
        None
    };

    let mut planar_buf: Vec<Vec<f32>> = vec![Vec::with_capacity(chunk_size * 2); target_channels];
    let mut remapped = Vec::<f32>::new();
    let mut interleaved_out = Vec::<f32>::new();
    let mut sample_buf: Option<SampleBuffer<f32>> = None;
    let mut pending_seek: Option<PendingSeek> = None;
    let mut total_pushed: u64 = 0;

    loop {
        if stop_flag.load(Ordering::Relaxed) {
            return Ok(());
        }

        while let Ok(cmd) = ctrl_rx.try_recv() {
            match cmd {
                DecodeControl::Stop => return Ok(()),
                DecodeControl::Seek { position_ms, seq } => {
                    pending_seek = Some(PendingSeek { position_ms, seq });
                }
            }
        }

        if let Some(seek) = pending_seek.take() {
            skip_frames = seek_reader(
                format.as_mut(),
                track_id,
                time_base,
                src_sr,
                seek.position_ms,
            );
            decoder.reset();
            if let Some(ref mut rs) = resampler {
                rs.reset();
            }
            for ch in &mut planar_buf {
                ch.clear();
            }
            signals.finished.store(false, Ordering::Release);
            signals.flush_to.store(total_pushed, Ordering::Release);
            signals.seek_done.store(seek.seq, Ordering::Release);
        }

        let packet = match format.next_packet() {
            Ok(pkt) => pkt,
            Err(SymphoniaError::IoError(err))
                if err.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                signals.finished.store(true, Ordering::Release);
                // Reste vivant pour accepter un Seek ou un Stop propre.
                match wait_for_seek(&ctrl_rx) {
                    Some(seek) => {
                        pending_seek = Some(seek);
                        continue;
                    }
                    None => return Ok(()),
                }
            }
            Err(SymphoniaError::ResetRequired) => {
                decoder.reset();
                continue;
            }
            Err(err) => {
                tracing::warn!("Erreur lecture paquet symphonia: {err}");
                signals.finished.store(true, Ordering::Release);
                match wait_for_seek(&ctrl_rx) {
                    Some(seek) => {
                        pending_seek = Some(seek);
                        continue;
                    }
                    None => return Ok(()),
                }
            }
        };

        if packet.track_id() != track_id {
            continue;
        }

        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(SymphoniaError::IoError(_)) => continue,
            Err(err) => {
                tracing::warn!("Erreur décodage symphonia: {err}");
                continue;
            }
        };

        let spec = *decoded.spec();
        let dec_ch = spec.channels.count().max(1);
        let frames = decoded.frames();
        if frames == 0 {
            continue;
        }

        let buf = sample_buf.get_or_insert_with(|| SampleBuffer::<f32>::new(frames as u64, spec));
        if buf.capacity() < frames * dec_ch {
            *buf = SampleBuffer::<f32>::new(frames as u64, spec);
        }
        buf.copy_interleaved_ref(decoded);
        let skipped = skip_frames.min(frames);
        skip_frames -= skipped;
        if skipped == frames {
            continue;
        }
        let samples = &buf.samples()[skipped * dec_ch..];

        remap_channels(samples, dec_ch.max(src_ch.min(dec_ch)), target_channels, &mut remapped);

        if let Some(ref mut rs) = resampler {
            let total_frames = remapped.len() / target_channels;
            for f in 0..total_frames {
                let base = f * target_channels;
                for c in 0..target_channels {
                    planar_buf[c].push(remapped[base + c]);
                }
            }

            while planar_buf[0].len() >= chunk_size {
                let mut input_chunks: Vec<Vec<f32>> = Vec::with_capacity(target_channels);
                for ch in &mut planar_buf {
                    input_chunks.push(ch.drain(..chunk_size).collect());
                }
                match rs.process(&input_chunks, None) {
                    Ok(out_planar) => {
                        let out_frames = out_planar.first().map(|c| c.len()).unwrap_or(0);
                        interleaved_out.clear();
                        interleaved_out.reserve(out_frames * target_channels);
                        for f in 0..out_frames {
                            for ch in &out_planar {
                                interleaved_out.push(ch[f]);
                            }
                        }
                        if !push_interleaved(
                            &mut prod,
                            &interleaved_out,
                            &stop_flag,
                            &ctrl_rx,
                            &mut pending_seek,
                            &mut total_pushed,
                        ) {
                            return Ok(());
                        }
                        // Un seek est arrivé : le reste de ce bloc est déjà périmé.
                        if pending_seek.is_some() {
                            break;
                        }
                    }
                    Err(err) => {
                        tracing::warn!("Erreur resampler rubato: {err}");
                        break;
                    }
                }
            }
        } else if !push_interleaved(
            &mut prod,
            &remapped,
            &stop_flag,
            &ctrl_rx,
            &mut pending_seek,
            &mut total_pushed,
        ) {
            return Ok(());
        }
    }
}

/// Paquets analysés au début d'un fichier reçu (environ une seconde de musique).
const VERIFY_PACKETS: usize = 64;

/// Vérifie d'après son contenu qu'un fichier est réellement de l'audio, quelle que soit
/// l'extension annoncée. Reconnaître l'en-tête ne suffit pas : le lecteur MP3 trouve de faux
/// débuts de trame dans n'importe quelles données, d'où le décodage des premiers paquets.
pub fn verify_audio_content(path: &Path, ext: &str) -> Result<()> {
    let mut input = MediaInput::file(path)?;
    input.ext = Some(ext.to_string());
    verify_audio_input(input)
}

/// Même contrôle sur le début d'un fichier en cours de réception.
pub fn verify_incoming_audio(file: &IncomingFile, stop: Arc<AtomicBool>) -> Result<()> {
    verify_audio_input(MediaInput::incoming(file, stop))
}

fn verify_audio_input(input: MediaInput) -> Result<()> {
    let (good, bad) = count_decodable_packets(input)?;
    if good == 0 || bad * 4 > good {
        return Err(anyhow!("Contenu non audio ({good} paquets valides, {bad} invalides)."));
    }
    Ok(())
}

fn count_decodable_packets(input: MediaInput) -> Result<(usize, usize)> {
    let mut format = input.probe()?;
    let track = format
        .default_track()
        .ok_or_else(|| anyhow!("Aucune piste audio trouvée."))?;
    let track_id = track.id;
    let codec = track.codec_params.codec;
    // Opus n'a pas de décodeur ici : seule la structure du conteneur est vérifiée.
    let mut decoder = match symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
    {
        Ok(decoder) => Some(decoder),
        Err(_) if codec == CODEC_TYPE_OPUS => None,
        Err(e) => return Err(anyhow!("Codec audio non pris en charge : {e}")),
    };

    let (mut good, mut bad) = (0, 0);
    while good + bad < VERIFY_PACKETS {
        let Ok(packet) = format.next_packet() else {
            break;
        };
        if packet.track_id() != track_id {
            continue;
        }
        let valid = match decoder.as_mut() {
            Some(decoder) => decoder.decode(&packet).is_ok(),
            None => !packet.data.is_empty(),
        };
        if valid {
            good += 1;
        } else {
            bad += 1;
        }
    }
    Ok((good, bad))
}

#[cfg(test)]
mod verify_tests {
    use super::*;

    fn verify(bytes: &[u8], ext: &str) -> Result<()> {
        let path = std::env::temp_dir().join(format!("rodillos-verify-{}", uuid::Uuid::new_v4()));
        std::fs::write(&path, bytes).expect("écriture");
        let verdict = verify_audio_content(&path, ext);
        let _ = std::fs::remove_file(&path);
        verdict
    }

    /// Trame MP3 silencieuse valide (MPEG-1 Layer III, 128 kbit/s, 44,1 kHz).
    fn silent_mp3_frame() -> Vec<u8> {
        let mut frame = vec![0xFF, 0xFB, 0x90, 0x00];
        frame.resize(417, 0);
        frame
    }

    #[test]
    fn content_decides_not_the_extension() {
        let mp3 = silent_mp3_frame().repeat(100);
        assert!(verify(&mp3, "mp3").is_ok());
        assert!(verify(&mp3, "flac").is_ok());
        assert!(verify(b"MZ\x90 programme".repeat(5_000).as_slice(), "mp3").is_err());
        assert!(verify(&[0; 200_000], "wav").is_err());
        assert!(verify(b"", "mp3").is_err());
    }

    #[test]
    fn recognized_header_followed_by_other_data_is_refused() {
        // Des en-têtes de trame plausibles, mais un contenu impossible à décoder.
        let mut fake = silent_mp3_frame().repeat(4);
        for _ in 0..100 {
            let mut frame = silent_mp3_frame();
            frame[4..].fill(0xFF);
            fake.extend(frame);
        }
        assert!(verify(&fake, "mp3").is_err());
    }
}
