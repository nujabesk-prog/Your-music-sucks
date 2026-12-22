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

use crate::audio_decode::{run_decode_loop, DecodeControl, DecodeSignals};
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
    /// Le morceau est terminé et tout son contenu a été joué.
    playback_ended: AtomicBool,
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
            playback_ended: AtomicBool::new(false),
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

/// Extrémité « lecture » du ringbuf, possédée par le callback `cpal`
/// (zéro allocation, zéro mutex, zéro panique).
struct OutputFeeder {
    cons: HeapCons<f32>,
    signals: Arc<DecodeSignals>,
    atomics: Arc<SharedAudioAtomics>,
    channels: usize,
    /// Nombre total d'échantillons retirés du ringbuf (lus ou jetés).
    popped: u64,
}

impl OutputFeeder {
    /// Remplit `out` en convertissant chaque échantillon ; complète par `silence`.
    #[inline]
    fn fill<T: Copy>(&mut self, out: &mut [T], silence: T, convert: impl Fn(f32) -> T) {
        let seeking = self.signals.seek_requested.load(Ordering::Acquire)
            != self.signals.seek_done.load(Ordering::Acquire);
        if seeking {
            out.fill(silence);
            return;
        }

        // Jette l'ancien son encore en tampon après un seek, même en pause,
        // pour que le décodeur puisse précharger la nouvelle position.
        let flush_to = self.signals.flush_to.load(Ordering::Acquire);
        if self.popped < flush_to {
            let stale = (flush_to - self.popped) as usize;
            self.popped += self.cons.skip(stale) as u64;
        }

        if !self.atomics.is_playing.load(Ordering::Relaxed) {
            out.fill(silence);
            return;
        }

        // Lu avant de vider le tampon : garantit qu'aucun échantillon n'arrivera ensuite.
        let finished = self.signals.finished.load(Ordering::Acquire);
        let gain = self.atomics.effective_gain();
        let mut read = 0usize;
        for slot in out.iter_mut() {
            match self.cons.try_pop() {
                Some(sample) => {
                    *slot = convert(sanitize_sample(sample * gain));
                    read += 1;
                }
                None => break,
            }
        }
        out[read..].fill(silence);
        self.popped += read as u64;

        if self.channels > 0 && read > 0 {
            self.atomics
                .played_frames
                .fetch_add((read / self.channels) as u64, Ordering::Relaxed);
        }
        if finished && read < out.len() {
            self.atomics.playback_ended.store(true, Ordering::Release);
        }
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
    cons: HeapCons<f32>,
    signals: Arc<DecodeSignals>,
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

    let mut feeder = OutputFeeder {
        cons,
        signals,
        atomics,
        channels,
        popped: 0,
    };

    let stream = match sample_format {
        SampleFormat::F32 => device.build_output_stream(
            &config,
            move |data: &mut [f32], _| feeder.fill(data, 0.0, |s| s),
            err_fn,
            None,
        ),
        SampleFormat::I16 => device.build_output_stream(
            &config,
            move |data: &mut [i16], _| feeder.fill(data, 0, |s| (s * i16::MAX as f32) as i16),
            err_fn,
            None,
        ),
        SampleFormat::U16 => device.build_output_stream(
            &config,
            move |data: &mut [u16], _| {
                feeder.fill(data, u16::MAX / 2, |s| {
                    ((s * 0.5 + 0.5) * u16::MAX as f32) as u16
                });
            },
            err_fn,
            None,
        ),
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
    signals: Arc<DecodeSignals>,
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
    atomics.playback_ended.store(false, Ordering::Relaxed);

    let signals = Arc::new(DecodeSignals::default());
    let (stream, sample_rate, channels) =
        build_cpal_stream(&device, cons, Arc::clone(&signals), Arc::clone(atomics))?;

    let initial_frames = (initial_pos_ms.saturating_mul(u64::from(sample_rate))) / 1000;
    atomics.played_frames.store(initial_frames, Ordering::Relaxed);

    let (ctrl_tx, ctrl_rx) = mpsc::channel::<DecodeControl>();
    let decode_stop = Arc::new(AtomicBool::new(false));
    let thread_stop = Arc::clone(&decode_stop);
    let thread_signals = Arc::clone(&signals);
    let path_clone = path.clone();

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
                Arc::clone(&thread_signals),
            );
            if let Err(err) = res {
                tracing::error!("Erreur thread de décodage audio: {err}");
            }
            // Un fichier illisible compte comme terminé : l'hôte peut passer au suivant.
            thread_signals.finished.store(true, Ordering::Release);
        })
        .map_err(|e| anyhow!("Impossible de lancer le thread de décodage: {e}"))?;

    atomics.is_playing.store(start_playing, Ordering::Relaxed);

    Ok(ActivePipeline {
        _stream: stream,
        decode_ctrl: ctrl_tx,
        decode_stop,
        signals,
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
                    // Le callback se tait dès cette ligne, jusqu'à l'acquittement du décodeur.
                    let seq = pipe.signals.seek_requested.fetch_add(1, Ordering::AcqRel) + 1;
                    atomics.played_frames.store(frames, Ordering::Relaxed);
                    atomics.playback_ended.store(false, Ordering::Relaxed);
                    let seek = DecodeControl::Seek {
                        position_ms: ms,
                        seq,
                    };
                    if pipe.decode_ctrl.send(seek).is_err() {
                        // Décodeur arrêté (fichier illisible) : ne pas rester muet indéfiniment.
                        pipe.signals.seek_done.store(seq, Ordering::Release);
                    }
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

    /// `true` une fois le morceau chargé entièrement joué (tampon vidé compris).
    pub fn playback_ended(&self) -> bool {
        self.atomics.playback_ended.load(Ordering::Acquire)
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
    use ringbuf::traits::Observer;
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

    /// WAV PCM 16 bits stéréo où chaque seconde a sa propre amplitude (seconde N = N * 1000).
    fn write_stepped_wav(name: &str, sample_rate: u32, secs: u32) -> PathBuf {
        let frames = sample_rate * secs;
        let data_bytes = frames * 4;
        let mut wav = Vec::with_capacity(44 + data_bytes as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&sample_rate.to_le_bytes());
        wav.extend_from_slice(&(sample_rate * 4).to_le_bytes());
        wav.extend_from_slice(&4u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_bytes.to_le_bytes());
        for frame in 0..frames {
            let value = ((frame / sample_rate) as i16 * 1000).to_le_bytes();
            wav.extend_from_slice(&value);
            wav.extend_from_slice(&value);
        }
        let path = std::env::temp_dir().join(format!("{name}-{}.wav", uuid::Uuid::new_v4()));
        std::fs::write(&path, &wav).expect("write wav");
        path
    }

    struct TestPipeline {
        feeder: OutputFeeder,
        ctrl: mpsc::Sender<DecodeControl>,
        thread: thread::JoinHandle<()>,
    }

    fn start_test_pipeline(path: &std::path::Path, sample_rate: u32) -> TestPipeline {
        let (prod, cons) = HeapRb::<f32>::new(48_000 * 2 * 2).split();
        let signals = Arc::new(DecodeSignals::default());
        let atomics = Arc::new(SharedAudioAtomics::new());
        atomics.volume_bits.store(1.0_f32.to_bits(), Ordering::Relaxed);
        atomics.is_playing.store(true, Ordering::Relaxed);
        let (ctrl, ctrl_rx) = mpsc::channel();
        let path = path.to_path_buf();
        let thread_signals = Arc::clone(&signals);
        let thread = thread::spawn(move || {
            run_decode_loop(
                &path,
                sample_rate,
                2,
                0,
                prod,
                ctrl_rx,
                Arc::new(AtomicBool::new(false)),
                thread_signals,
            )
            .expect("decode");
        });
        TestPipeline {
            feeder: OutputFeeder {
                cons,
                signals,
                atomics,
                channels: 2,
                popped: 0,
            },
            ctrl,
            thread,
        }
    }

    fn wait_until(what: &str, mut ready: impl FnMut() -> bool) {
        let start = std::time::Instant::now();
        while !ready() {
            assert!(start.elapsed().as_secs() < 20, "délai dépassé : {what}");
            thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    #[test]
    fn seek_discards_all_buffered_audio_and_lands_on_target() {
        // 44,1 kHz : lecture directe ; 48 kHz en sortie : passe par le rééchantillonneur.
        for output_rate in [44_100, 48_000] {
            let path = write_stepped_wav("rodillos-seek", 44_100, 12);
            let mut pipe = start_test_pipeline(&path, output_rate);
            wait_until("tampon plein", || pipe.feeder.cons.vacant_len() == 0);

            pipe.feeder.signals.seek_requested.store(1, Ordering::Release);
            let mut out = vec![1.0_f32; 512];
            pipe.feeder.fill(&mut out, 0.0, |s| s);
            assert!(out.iter().all(|s| *s == 0.0), "silence attendu pendant le seek");

            let seek = DecodeControl::Seek {
                position_ms: 9_500,
                seq: 1,
            };
            pipe.ctrl.send(seek).expect("seek");
            let signals = Arc::clone(&pipe.feeder.signals);
            wait_until("seek acquitté", || {
                signals.seek_done.load(Ordering::Acquire) == 1
            });

            // Tout ce qui sort désormais doit venir de la 9e seconde ou d'après.
            let mut heard = Vec::new();
            wait_until("nouveau son", || {
                pipe.feeder.fill(&mut out, 0.0, |s| s);
                heard.extend(out.iter().copied().filter(|s| *s != 0.0));
                heard.len() > 20_000
            });
            let ninth = 9_000.0 / 32_768.0;
            // Les premières frames contiennent la montée du filtre de rééchantillonnage.
            for sample in &heard[1_000..20_000] {
                assert!(
                    (sample - ninth).abs() < 0.002,
                    "ancien son entendu après le seek ({output_rate} Hz) : {sample}"
                );
            }

            let _ = pipe.ctrl.send(DecodeControl::Stop);
            pipe.thread.join().expect("join");
            let _ = std::fs::remove_file(&path);
        }
    }

    #[test]
    fn playback_ended_only_after_every_sample_was_played() {
        let path = write_stepped_wav("rodillos-end", 44_100, 1);
        let mut pipe = start_test_pipeline(&path, 44_100);
        let signals = Arc::clone(&pipe.feeder.signals);
        wait_until("fin du décodage", || signals.finished.load(Ordering::Acquire));
        assert!(!pipe.feeder.atomics.playback_ended.load(Ordering::Acquire));

        let mut out = vec![0.0_f32; 512];
        while !pipe.feeder.atomics.playback_ended.load(Ordering::Acquire) {
            pipe.feeder.fill(&mut out, 0.0, |s| s);
        }
        let played = pipe.feeder.atomics.played_frames.load(Ordering::Relaxed);
        assert_eq!(played, 44_100);

        let _ = pipe.ctrl.send(DecodeControl::Stop);
        pipe.thread.join().expect("join");
        let _ = std::fs::remove_file(&path);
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
