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
use symphonia::core::formats::{FormatOptions, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::{MetadataOptions, StandardTagKey};
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;

use crate::room::{AudioFormat, AudioQuality};

/// Métadonnées réelles extraites d'un fichier audio via `symphonia`.
#[derive(Debug, Clone)]
pub struct ProbedAudioMetadata {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_ms: u64,
    pub quality: AudioQuality,
    pub file_ext: Option<String>,
}

/// Commandes envoyées au thread de décodage dédié.
#[derive(Debug)]
pub enum DecodeControl {
    Seek(u64),
    Stop,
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

    Ok(ProbedAudioMetadata {
        title: title.filter(|s| !s.trim().is_empty()).unwrap_or(fallback_title),
        artist: artist
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Artiste inconnu".to_string()),
        album: album.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
        duration_ms,
        quality,
        file_ext: ext,
    })
}

/// Convertit un bloc entrelacé `src` (`src_ch` canaux) en `dst_ch` canaux vers `out`.
fn remap_channels(src: &[f32], src_ch: usize, dst_ch: usize, out: &mut Vec<f32>) {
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
    pending_seek: &mut Option<u64>,
) -> bool {
    let mut offset = 0;
    while offset < samples.len() {
        if stop_flag.load(Ordering::Relaxed) {
            return false;
        }
        while let Ok(cmd) = ctrl_rx.try_recv() {
            match cmd {
                DecodeControl::Stop => return false,
                DecodeControl::Seek(ms) => {
                    *pending_seek = Some(ms);
                    return true;
                }
            }
        }
        let pushed = prod.push_slice(&samples[offset..]);
        offset += pushed;
        if offset < samples.len() {
            if prod.vacant_len() < 256 {
                thread::sleep(Duration::from_millis(2));
            }
        }
    }
    true
}

/// Lance la boucle de décodage `symphonia` (+ rééchantillonnage `rubato` si nécessaire)
/// qui alimente le `HeapProd<f32>` consommé par le callback temps réel `cpal`.
pub fn run_decode_loop(
    path: &Path,
    target_sample_rate: u32,
    target_channels: usize,
    initial_position_ms: u64,
    mut prod: HeapProd<f32>,
    ctrl_rx: std::sync::mpsc::Receiver<DecodeControl>,
    stop_flag: Arc<AtomicBool>,
    finished_flag: Arc<AtomicBool>,
    played_frames: Arc<AtomicU64>,
) -> Result<()> {
    let file = File::open(path).with_context(|| format!("Ouverture audio {}", path.display()))?;
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|e| anyhow!("Probing symphonia échoué: {e}"))?;

    let track = probed
        .format
        .default_track()
        .ok_or_else(|| anyhow!("Aucune piste audio par défaut"))?;
    let track_id = track.id;
    let codec_params = track.codec_params.clone();
    let src_sr = codec_params.sample_rate.unwrap_or(target_sample_rate);
    let src_ch = codec_params.channels.map(|c| c.count()).unwrap_or(2).max(1);

    let codecs: &CodecRegistry = symphonia::default::get_codecs();
    let mut decoder = codecs
        .make(&codec_params, &DecoderOptions::default())
        .map_err(|e| anyhow!("Création décodeur symphonia échouée: {e}"))?;

    if initial_position_ms > 0 {
        let seek_time = Time::from(initial_position_ms as f64 / 1000.0);
        let _ = probed.format.seek(
            SeekMode::Accurate,
            SeekTo::Time {
                time: seek_time,
                track_id: Some(track_id),
            },
        );
        let target_frames = (initial_position_ms.saturating_mul(u64::from(target_sample_rate))) / 1000;
        played_frames.store(target_frames, Ordering::Relaxed);
    }

    let needs_resample = src_sr != target_sample_rate && src_sr > 0 && target_sample_rate > 0;
    let chunk_size: usize = 1024;
    let mut resampler = if needs_resample {
        let params = SincInterpolationParameters {
            sinc_len: 128,
            f_cutoff: 0.95,
            interpolation: SincInterpolationType::Linear,
            oversampling_factor: 128,
            window: WindowFunction::BlackmanHarris2,
        };
        let ratio = target_sample_rate as f64 / src_sr as f64;
        Some(
            SincFixedIn::<f32>::new(ratio, 1.1, params, chunk_size, target_channels)
                .map_err(|e| anyhow!("Initialisation resampler rubato échouée: {e}"))?,
        )
    } else {
        None
    };

    let mut planar_buf: Vec<Vec<f32>> = vec![Vec::with_capacity(chunk_size * 2); target_channels];
    let mut remapped = Vec::<f32>::new();
    let mut interleaved_out = Vec::<f32>::new();
    let mut sample_buf: Option<SampleBuffer<f32>> = None;
    let mut pending_seek: Option<u64> = None;

    loop {
        if stop_flag.load(Ordering::Relaxed) {
            return Ok(());
        }

        while let Ok(cmd) = ctrl_rx.try_recv() {
            match cmd {
                DecodeControl::Stop => return Ok(()),
                DecodeControl::Seek(ms) => pending_seek = Some(ms),
            }
        }

        if let Some(seek_ms) = pending_seek.take() {
            let seek_time = Time::from(seek_ms as f64 / 1000.0);
            if let Err(err) = probed.format.seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time: seek_time,
                    track_id: Some(track_id),
                },
            ) {
                tracing::warn!("Seek symphonia échoué ({seek_ms}ms): {err}");
            }
            decoder.reset();
            for ch in &mut planar_buf {
                ch.clear();
            }
            let target_frames = (seek_ms.saturating_mul(u64::from(target_sample_rate))) / 1000;
            played_frames.store(target_frames, Ordering::Relaxed);
            finished_flag.store(false, Ordering::Relaxed);
        }

        let packet = match probed.format.next_packet() {
            Ok(pkt) => pkt,
            Err(SymphoniaError::IoError(err))
                if err.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                finished_flag.store(true, Ordering::Relaxed);
                // Reste vivant pour accepter un Seek ou un Stop propre.
                match ctrl_rx.recv() {
                    Ok(DecodeControl::Seek(ms)) => {
                        pending_seek = Some(ms);
                        continue;
                    }
                    Ok(DecodeControl::Stop) | Err(_) => return Ok(()),
                }
            }
            Err(SymphoniaError::ResetRequired) => {
                decoder.reset();
                continue;
            }
            Err(err) => {
                tracing::warn!("Erreur lecture paquet symphonia: {err}");
                finished_flag.store(true, Ordering::Relaxed);
                return Ok(());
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
        let samples = buf.samples();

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
                        ) {
                            return Ok(());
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
        ) {
            return Ok(());
        }
    }
}
