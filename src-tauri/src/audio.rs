//! Audio Manager — Moteur audio natif (`symphonia`, `rubato`, `ringbuf`, `cpal`).
//!
//! Architecture temps réel :
//! - Un thread dédié possède le `cpal::Stream` (garantit la portabilité Linux/Windows/macOS).
//! - Un thread de décodage dédié (`audio_decode.rs`) décode (`symphonia`) et rééchantillonne (`rubato`)
//!   vers un `ringbuf::HeapRb<f32>` lock-free.
//! - Le callback `cpal` ne fait AUCUNE allocation, AUCUN verrou bloquant et AUCUN `unwrap()`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;

use anyhow::{anyhow, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, SampleFormat, Stream, StreamConfig};
use ringbuf::traits::{Consumer, Split};
use ringbuf::{HeapCons, HeapRb};
use serde::{Deserialize, Serialize};

use crate::audio_decode::{run_decode_loop, DecodeControl};
pub use crate::audio_decode::{probe_audio_metadata, ProbedAudioMetadata};
use crate::room::TrackSource;

/// Calcule le gain de normalisation audio entre fichiers locaux (FLAC/WAV) et flux `yt-dlp`.
pub const fn compute_normalization_gain(enabled: bool, source: &TrackSource) -> f32 {
    if !enabled {
        return 1.0;
    }
    match source {
        // Les fichiers locaux masterisés sont souvent ~3 dB plus forts que les flux YouTube (-14 LUFS)
        TrackSource::LocalFile => 0.72,
        TrackSource::YouTube | TrackSource::SoundCloud | TrackSource::SpotifyResolved => 1.0,
    }
}

/// Description d'un périphérique de sortie audio (`cpal`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

enum EngineCmd {
    LoadFile {
        path: PathBuf,
        start_playing: bool,
        initial_pos_ms: u64,
    },
    Play,
    Pause,
    Seek(u64),
    Stop,
    SelectDevice(String),
}

struct SharedAudioAtomics {
    is_playing: AtomicBool,
    volume_bits: AtomicU32,
    norm_gain_bits: AtomicU32,
    played_frames: AtomicU64,
    sample_rate: AtomicU32,
    stream_failed: AtomicBool,
    decode_finished: AtomicBool,
}

impl SharedAudioAtomics {
    fn new() -> Self {
        Self {
            is_playing: AtomicBool::new(false),
            volume_bits: AtomicU32::new(0.85_f32.to_bits()),
            norm_gain_bits: AtomicU32::new(1.0_f32.to_bits()),
            played_frames: AtomicU64::new(0),
            sample_rate: AtomicU32::new(48_000),
            stream_failed: AtomicBool::new(false),
            decode_finished: AtomicBool::new(false),
        }
    }

    #[inline]
    fn effective_gain(&self) -> f32 {
        let vol = f32::from_bits(self.volume_bits.load(Ordering::Relaxed)).clamp(0.0, 1.0);
        let norm = f32::from_bits(self.norm_gain_bits.load(Ordering::Relaxed)).clamp(0.25, 1.5);
        vol * norm
    }
}

/// Sanitise un échantillon temps réel : bloque NaN, Inf, dénormaux et sature proprement à [-1, 1].
#[inline]
pub fn sanitize_sample(sample: f32) -> f32 {
    if !sample.is_finite() || sample.abs() < 1e-20 {
        0.0
    } else {
        sample.clamp(-1.0, 1.0)
    }
}

/// Remplit un buffer `cpal` `f32` depuis le ringbuf lock-free (zéro allocation, zéro mutex, zéro panique).
#[inline]
fn fill_output_f32(
    out: &mut [f32],
    cons: &mut HeapCons<f32>,
    atomics: &SharedAudioAtomics,
    channels: usize,
) {
    if !atomics.is_playing.load(Ordering::Relaxed) {
        out.fill(0.0);
        return;
    }

    let gain = atomics.effective_gain();
    let read = cons.pop_slice(out);
    for sample in &mut out[..read] {
        *sample = sanitize_sample(*sample * gain);
    }
    if read < out.len() {
        out[read..].fill(0.0);
    }

    if channels > 0 && read > 0 {
        let frames = (read / channels) as u64;
        atomics.played_frames.fetch_add(frames, Ordering::Relaxed);
    }
}

fn find_output_device(device_id: Option<&str>) -> Result<Device> {
    let host = cpal::default_host();
    if let Some(target) = device_id {
        if target != "default" {
            if let Ok(devices) = host.output_devices() {
                for dev in devices {
                    if dev.name().ok().as_deref() == Some(target) {
                        return Ok(dev);
                    }
                }
            }
            tracing::warn!("Périphérique audio « {target} » introuvable, repli sur défaut.");
        }
    }
    host.default_output_device()
        .ok_or_else(|| anyhow!("Aucun périphérique de sortie audio disponible"))
}

fn build_cpal_stream(
    device: &Device,
    mut cons: HeapCons<f32>,
    atomics: Arc<SharedAudioAtomics>,
) -> Result<(Stream, u32, usize)> {
    let supported = device
        .default_output_config()
        .map_err(|e| anyhow!("Configuration audio par défaut indisponible: {e}"))?;
    let sample_rate = supported.sample_rate().0;
    let channels = usize::from(supported.channels()).max(1);
    let sample_format = supported.sample_format();
    let config: StreamConfig = supported.into();

    atomics.sample_rate.store(sample_rate, Ordering::Relaxed);
    atomics.stream_failed.store(false, Ordering::Relaxed);

    let err_atomics = Arc::clone(&atomics);
    let err_fn = move |err: cpal::StreamError| {
        tracing::warn!("Erreur stream cpal (déconnexion périphérique ?): {err}");
        err_atomics.stream_failed.store(true, Ordering::Relaxed);
    };

    let stream = match sample_format {
        SampleFormat::F32 => {
            let cb_atomics = Arc::clone(&atomics);
            device.build_output_stream(
                &config,
                move |data: &mut [f32], _| {
                    fill_output_f32(data, &mut cons, &cb_atomics, channels);
                },
                err_fn,
                None,
            )
        }
        SampleFormat::I16 => {
            let cb_atomics = Arc::clone(&atomics);
            device.build_output_stream(
                &config,
                move |data: &mut [i16], _| {
                    if !cb_atomics.is_playing.load(Ordering::Relaxed) {
                        data.fill(0);
                        return;
                    }
                    let gain = cb_atomics.effective_gain();
                    let mut read = 0usize;
                    for slot in data.iter_mut() {
                        if let Some(s) = cons.try_pop() {
                            let scaled = sanitize_sample(s * gain);
                            *slot = (scaled * i16::MAX as f32) as i16;
                            read += 1;
                        } else {
                            *slot = 0;
                        }
                    }
                    if channels > 0 && read > 0 {
                        cb_atomics
                            .played_frames
                            .fetch_add((read / channels) as u64, Ordering::Relaxed);
                    }
                },
                err_fn,
                None,
            )
        }
        SampleFormat::U16 => {
            let cb_atomics = Arc::clone(&atomics);
            device.build_output_stream(
                &config,
                move |data: &mut [u16], _| {
                    if !cb_atomics.is_playing.load(Ordering::Relaxed) {
                        data.fill(u16::MAX / 2);
                        return;
                    }
                    let gain = cb_atomics.effective_gain();
                    let mut read = 0usize;
                    for slot in data.iter_mut() {
                        if let Some(s) = cons.try_pop() {
                            let scaled = sanitize_sample(s * gain);
                            *slot = ((scaled * 0.5 + 0.5) * u16::MAX as f32) as u16;
                            read += 1;
                        } else {
                            *slot = u16::MAX / 2;
                        }
                    }
                    if channels > 0 && read > 0 {
                        cb_atomics
                            .played_frames
                            .fetch_add((read / channels) as u64, Ordering::Relaxed);
                    }
                },
                err_fn,
                None,
            )
        }
        other => {
            return Err(anyhow!("Format de sortie cpal non pris en charge: {other:?}"));
        }
    }
    .map_err(|e| anyhow!("Construction du stream cpal échouée: {e}"))?;

    stream
        .play()
        .map_err(|e| anyhow!("Démarrage du stream cpal échoué: {e}"))?;

    Ok((stream, sample_rate, channels))
}

struct ActivePipeline {
    _stream: Stream,
    decode_ctrl: mpsc::Sender<DecodeControl>,
    decode_stop: Arc<AtomicBool>,
    decode_thread: Option<thread::JoinHandle<()>>,
    path: PathBuf,
}

impl ActivePipeline {
    fn shutdown(mut self) {
        self.decode_stop.store(true, Ordering::Relaxed);
        let _ = self.decode_ctrl.send(DecodeControl::Stop);
        if let Some(handle) = self.decode_thread.take() {
            let _ = handle.join();
        }
    }
}

fn spawn_pipeline(
    path: PathBuf,
    device_id: Option<&str>,
    initial_pos_ms: u64,
    start_playing: bool,
    atomics: &Arc<SharedAudioAtomics>,
) -> Result<ActivePipeline> {
    let device = find_output_device(device_id)?;
    // ~1.5 seconde de tampon lock-free à 48kHz stéréo
    let rb = HeapRb::<f32>::new(48_000 * 2 * 2);
    let (prod, cons) = rb.split();

    atomics.is_playing.store(false, Ordering::Relaxed);
    atomics.decode_finished.store(false, Ordering::Relaxed);

    let (stream, sample_rate, channels) = build_cpal_stream(&device, cons, Arc::clone(atomics))?;

    let initial_frames = (initial_pos_ms.saturating_mul(u64::from(sample_rate))) / 1000;
    atomics.played_frames.store(initial_frames, Ordering::Relaxed);

    let (ctrl_tx, ctrl_rx) = mpsc::channel::<DecodeControl>();
    let decode_stop = Arc::new(AtomicBool::new(false));
    let thread_stop = Arc::clone(&decode_stop);
    let thread_finished = Arc::new(AtomicBool::new(false));
    let thread_played = Arc::new(AtomicU64::new(initial_frames));
    let path_clone = path.clone();

    // Synchronise les flags atomiques partagés
    let atomics_for_thread = Arc::clone(atomics);
    let handle = thread::Builder::new()
        .name("vinyl-audio-decode".to_string())
        .spawn(move || {
            let res = run_decode_loop(
                &path_clone,
                sample_rate,
                channels,
                initial_pos_ms,
                prod,
                ctrl_rx,
                thread_stop,
                Arc::clone(&thread_finished),
                Arc::clone(&thread_played),
            );
            if let Err(err) = res {
                tracing::error!("Erreur thread de décodage audio: {err}");
            }
            if thread_finished.load(Ordering::Relaxed) {
                atomics_for_thread
                    .decode_finished
                    .store(true, Ordering::Relaxed);
            }
        })
        .map_err(|e| anyhow!("Impossible de lancer le thread de décodage: {e}"))?;

    atomics.is_playing.store(start_playing, Ordering::Relaxed);

    Ok(ActivePipeline {
        _stream: stream,
        decode_ctrl: ctrl_tx,
        decode_stop,
        decode_thread: Some(handle),
        path,
    })
}

fn audio_engine_thread(rx: mpsc::Receiver<EngineCmd>, atomics: Arc<SharedAudioAtomics>) {
    let mut selected_device: Option<String> = None;
    let mut active: Option<ActivePipeline> = None;

    while let Ok(cmd) = rx.recv() {
        // Reprise automatique si le périphérique actif s'est déconnecté de façon imprévue.
        if atomics.stream_failed.swap(false, Ordering::Relaxed) {
            if let Some(prev) = active.take() {
                let path = prev.path.clone();
                let was_playing = atomics.is_playing.load(Ordering::Relaxed);
                let sr = atomics.sample_rate.load(Ordering::Relaxed).max(1);
                let pos_ms = (atomics.played_frames.load(Ordering::Relaxed) * 1000) / u64::from(sr);
                prev.shutdown();
                selected_device = None;
                match spawn_pipeline(path, None, pos_ms, was_playing, &atomics) {
                    Ok(rebuilt) => {
                        tracing::info!("Stream audio recréé sur le périphérique par défaut.");
                        active = Some(rebuilt);
                    }
                    Err(err) => tracing::error!("Échec de reprise audio après déconnexion: {err}"),
                }
            }
        }

        match cmd {
            EngineCmd::LoadFile {
                path,
                start_playing,
                initial_pos_ms,
            } => {
                if let Some(prev) = active.take() {
                    prev.shutdown();
                }
                match spawn_pipeline(
                    path,
                    selected_device.as_deref(),
                    initial_pos_ms,
                    start_playing,
                    &atomics,
                ) {
                    Ok(pipeline) => active = Some(pipeline),
                    Err(err) => tracing::error!("Chargement fichier audio échoué: {err}"),
                }
            }
            EngineCmd::Play => {
                atomics.is_playing.store(true, Ordering::Relaxed);
            }
            EngineCmd::Pause => {
                atomics.is_playing.store(false, Ordering::Relaxed);
            }
            EngineCmd::Seek(ms) => {
                if let Some(ref pipe) = active {
                    let sr = atomics.sample_rate.load(Ordering::Relaxed).max(1);
                    let frames = (ms.saturating_mul(u64::from(sr))) / 1000;
                    atomics.played_frames.store(frames, Ordering::Relaxed);
                    let _ = pipe.decode_ctrl.send(DecodeControl::Seek(ms));
                }
            }
            EngineCmd::Stop => {
                atomics.is_playing.store(false, Ordering::Relaxed);
                if let Some(prev) = active.take() {
                    prev.shutdown();
                }
                atomics.played_frames.store(0, Ordering::Relaxed);
            }
            EngineCmd::SelectDevice(device_id) => {
                selected_device = if device_id == "default" {
                    None
                } else {
                    Some(device_id)
                };
                // Changement à chaud sans redémarrer l'application
                if let Some(prev) = active.take() {
                    let path = prev.path.clone();
                    let was_playing = atomics.is_playing.load(Ordering::Relaxed);
                    let sr = atomics.sample_rate.load(Ordering::Relaxed).max(1);
                    let pos_ms =
                        (atomics.played_frames.load(Ordering::Relaxed) * 1000) / u64::from(sr);
                    prev.shutdown();
                    match spawn_pipeline(
                        path,
                        selected_device.as_deref(),
                        pos_ms,
                        was_playing,
                        &atomics,
                    ) {
                        Ok(rebuilt) => active = Some(rebuilt),
                        Err(err) => {
                            tracing::error!("Changement de périphérique audio échoué: {err}")
                        }
                    }
                }
            }
        }
    }

    if let Some(prev) = active.take() {
        prev.shutdown();
    }
}

/// Façade thread-safe (`Send + Sync`) du moteur audio natif.
pub struct AudioManager {
    tx: mpsc::Sender<EngineCmd>,
    atomics: Arc<SharedAudioAtomics>,
    selected_device_id: Option<String>,
}

impl Default for AudioManager {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioManager {
    pub fn new() -> Self {
        let atomics = Arc::new(SharedAudioAtomics::new());
        let (tx, rx) = mpsc::channel();
        let thread_atomics = Arc::clone(&atomics);
        let _ = thread::Builder::new()
            .name("vinyl-audio-engine".to_string())
            .spawn(move || audio_engine_thread(rx, thread_atomics));

        Self {
            tx,
            atomics,
            selected_device_id: None,
        }
    }

    pub fn volume(&self) -> f32 {
        f32::from_bits(self.atomics.volume_bits.load(Ordering::Relaxed))
    }

    pub fn set_volume(&mut self, volume: f32) {
        let clamped = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.atomics
            .volume_bits
            .store(clamped.to_bits(), Ordering::Relaxed);
    }

    pub fn set_normalization_gain(&self, gain: f32) {
        let clamped = if gain.is_finite() {
            gain.clamp(0.25, 1.5)
        } else {
            1.0
        };
        self.atomics
            .norm_gain_bits
            .store(clamped.to_bits(), Ordering::Relaxed);
    }

    pub fn position_ms(&self) -> u64 {
        let sr = self.atomics.sample_rate.load(Ordering::Relaxed).max(1);
        (self.atomics.played_frames.load(Ordering::Relaxed) * 1000) / u64::from(sr)
    }

    pub fn is_playing(&self) -> bool {
        self.atomics.is_playing.load(Ordering::Relaxed)
    }

    pub fn is_decode_finished(&self) -> bool {
        self.atomics.decode_finished.load(Ordering::Relaxed)
    }

    pub fn load_file(&self, path: PathBuf, start_playing: bool, initial_pos_ms: u64) {
        let _ = self.tx.send(EngineCmd::LoadFile {
            path,
            start_playing,
            initial_pos_ms,
        });
    }

    pub fn play(&self) {
        let _ = self.tx.send(EngineCmd::Play);
    }

    pub fn pause(&self) {
        let _ = self.tx.send(EngineCmd::Pause);
    }

    pub fn seek(&self, position_ms: u64) {
        let _ = self.tx.send(EngineCmd::Seek(position_ms));
    }

    pub fn stop(&self) {
        let _ = self.tx.send(EngineCmd::Stop);
    }

    pub fn select_device(&mut self, device_id: String) {
        self.selected_device_id = Some(device_id.clone());
        let _ = self.tx.send(EngineCmd::SelectDevice(device_id));
    }

    /// Énumère les périphériques de sortie réels exposés par `cpal` (PipeWire/ALSA, WASAPI, CoreAudio).
    pub fn list_devices(&self) -> Vec<AudioDeviceInfo> {
        let host = cpal::default_host();
        let default_name = host.default_output_device().and_then(|d| d.name().ok());

        let mut list = vec![AudioDeviceInfo {
            id: "default".to_string(),
            name: match &default_name {
                Some(n) => format!("Par défaut ({n})"),
                None => "Sortie système par défaut".to_string(),
            },
            is_default: true,
        }];

        if let Ok(devices) = host.output_devices() {
            for dev in devices {
                if let Ok(name) = dev.name() {
                    if !list.iter().any(|d| d.id == name) {
                        list.push(AudioDeviceInfo {
                            id: name.clone(),
                            name,
                            is_default: false,
                        });
                    }
                }
            }
        }
        list
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::room::AudioFormat;
    use std::io::Write;

    #[test]
    fn sanitize_sample_blocks_nan_inf_denormals_and_clipping() {
        assert_eq!(sanitize_sample(f32::NAN), 0.0);
        assert_eq!(sanitize_sample(f32::INFINITY), 0.0);
        assert_eq!(sanitize_sample(f32::NEG_INFINITY), 0.0);
        assert_eq!(sanitize_sample(1e-30), 0.0);
        assert_eq!(sanitize_sample(2.5), 1.0);
        assert_eq!(sanitize_sample(-3.0), -1.0);
        assert!((sanitize_sample(0.42) - 0.42).abs() < 1e-6);
    }

    #[test]
    fn normalization_gain_attenuates_local_when_enabled_and_is_unity_when_disabled() {
        assert_eq!(compute_normalization_gain(false, &TrackSource::LocalFile), 1.0);
        assert_eq!(compute_normalization_gain(false, &TrackSource::YouTube), 1.0);
        assert!(compute_normalization_gain(true, &TrackSource::LocalFile) < 1.0);
        assert_eq!(compute_normalization_gain(true, &TrackSource::YouTube), 1.0);
    }

    #[test]
    fn symphonia_probes_valid_pcm_wav_as_lossless() {
        // Génère un petit WAV PCM 16-bit 44.1kHz stéréo de 0.1s dans /tmp
        let sample_rate: u32 = 44_100;
        let channels: u16 = 2;
        let bits: u16 = 16;
        let frames: u32 = 4_410;
        let data_bytes = frames * u32::from(channels) * u32::from(bits / 8);

        let mut wav = Vec::with_capacity(44 + data_bytes as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&channels.to_le_bytes());
        wav.extend_from_slice(&sample_rate.to_le_bytes());
        let byte_rate = sample_rate * u32::from(channels) * u32::from(bits / 8);
        wav.extend_from_slice(&byte_rate.to_le_bytes());
        let block_align = channels * (bits / 8);
        wav.extend_from_slice(&block_align.to_le_bytes());
        wav.extend_from_slice(&bits.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_bytes.to_le_bytes());
        wav.resize(44 + data_bytes as usize, 0);

        let tmp_path = std::env::temp_dir().join("vinyl_p2p_probe_test.wav");
        let mut f = std::fs::File::create(&tmp_path).expect("create temp wav");
        f.write_all(&wav).expect("write temp wav");
        drop(f);

        let meta = probe_audio_metadata(&tmp_path).expect("probe wav");
        let _ = std::fs::remove_file(&tmp_path);

        assert_eq!(meta.quality.format, AudioFormat::Wav);
        assert!(meta.quality.is_lossless);
        assert_eq!(meta.quality.sample_rate_hz, Some(44_100));
        assert_eq!(meta.duration_ms, 100);
    }
}
