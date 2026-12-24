//! Entrée son : liste des entrées et capture (carte son, micro ou son de l'ordinateur).
//!
//! Rien n'est capté tant qu'une [`InputCapture`] n'est pas ouverte, et la fermer coupe l'entrée.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, FromSample, Sample, SampleFormat, SizedSample, Stream, StreamConfig, SupportedStreamConfig};
use ringbuf::traits::{Consumer, Observer, Producer, Split};
use ringbuf::{HeapCons, HeapProd, HeapRb};
use serde::{Deserialize, Serialize};

use crate::audio::AudioDeviceInfo;
use crate::input_monitor::{new_tap, Tap, TapWriter};
use crate::live_codec::LiveFormat;

/// Entrée par défaut du système.
pub const DEFAULT_INPUT: &str = "default";
/// Ce que joue l'ordinateur (Ableton, navigateur...).
pub const COMPUTER_SOUND: &str = "computer";

/// Sans un seul échantillon pendant ce temps, l'entrée est considérée comme débranchée.
const DEAD_INPUT_TIMEOUT: Duration = Duration::from_secs(5);
/// Attente entre deux lectures du tampon, plus courte qu'un bloc de 20 ms.
const POLL_INTERVAL: Duration = Duration::from_millis(8);

/// Voies de l'entrée à garder. Une guitare branchée sur la première prise d'une carte son
/// n'occupe que la voie de gauche : « gauche » la fait entendre des deux côtés.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputChannels {
    #[default]
    Stereo,
    Left,
    Right,
}

impl InputChannels {
    /// Voies entendues à gauche et à droite.
    fn ears(self, device_channels: usize) -> [usize; 2] {
        match self {
            Self::Stereo if device_channels > 1 => [0, 1],
            Self::Right if device_channels > 1 => [1, 1],
            _ => [0, 0],
        }
    }
}

/// Entrée choisie dans les réglages.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InputChoice {
    /// `None` : entrée par défaut du système.
    pub device: Option<String>,
    pub channels: InputChannels,
}

impl InputChoice {
    /// Rejouer ici le son de l'ordinateur le capterait de nouveau, en boucle.
    pub fn can_be_monitored(&self) -> bool {
        self.device() != COMPUTER_SOUND
    }

    fn device(&self) -> &str {
        self.device.as_deref().unwrap_or(DEFAULT_INPUT)
    }
}

/// Entrées disponibles. Vide si l'ordinateur n'en a aucune.
pub fn list_inputs() -> Vec<AudioDeviceInfo> {
    #[cfg(target_os = "linux")]
    if let Some(inputs) = pulse::list_inputs() {
        return inputs;
    }
    let host = cpal::default_host();
    let mut inputs = Vec::new();
    if let Some(name) = host.default_input_device().and_then(|d| d.name().ok()) {
        inputs.push(input_info(DEFAULT_INPUT, format!("Par défaut ({name})")));
    }
    if cfg!(windows) && host.default_output_device().is_some() {
        inputs.push(input_info(COMPUTER_SOUND, "Son de l'ordinateur".to_string()));
    }
    for name in host.input_devices().into_iter().flatten().filter_map(|d| d.name().ok()) {
        if !inputs.iter().any(|known| known.id == name) {
            inputs.push(input_info(&name, name.clone()));
        }
    }
    inputs
}

fn input_info(id: &str, name: String) -> AudioDeviceInfo {
    AudioDeviceInfo {
        id: id.to_string(),
        name,
        is_default: id == DEFAULT_INPUT,
    }
}

/// Ce qui alimente le tampon. Le détruire coupe la capture.
enum Source {
    /// Le second flux joue du silence : sans lui, Windows ne livre rien quand rien ne joue.
    Device { _input: Stream, _silence: Option<Stream> },
    #[cfg(target_os = "linux")]
    Pulse(#[allow(dead_code, reason = "arrête parec une fois détruit")] pulse::Recorder),
}

/// Entrée ouverte. Reste sur le fil qui l'a ouverte.
pub struct InputCapture {
    _source: Source,
    cons: HeapCons<f32>,
    tap: Tap,
    failed: Arc<AtomicBool>,
    device_channels: usize,
    channels: InputChannels,
    format: LiveFormat,
    raw: Vec<f32>,
    last_block: Instant,
}

impl InputCapture {
    pub fn open(choice: &InputChoice) -> Result<Self> {
        #[cfg(target_os = "linux")]
        if pulse::is_available() {
            return Self::open_pulse(choice);
        }
        Self::open_device(choice)
    }

    fn open_device(choice: &InputChoice) -> Result<Self> {
        let host = cpal::default_host();
        let computer = choice.device() == COMPUTER_SOUND;
        let device = match choice.device() {
            DEFAULT_INPUT => host.default_input_device(),
            // WASAPI capte le son d'une sortie ouverte comme une entrée.
            COMPUTER_SOUND if cfg!(windows) => host.default_output_device(),
            name => host
                .input_devices()?
                .find(|d| d.name().ok().as_deref() == Some(name)),
        }
        .ok_or_else(|| anyhow!("Entrée « {} » introuvable", choice.device()))?;
        let config = if computer {
            device.default_output_config()?
        } else {
            device.default_input_config()?
        };
        let (rate, device_channels) = (config.sample_rate().0, usize::from(config.channels()));
        let (prod, cons) = new_buffer(rate, device_channels);
        let failed = Arc::new(AtomicBool::new(false));
        let silence = computer.then(|| play_silence(&device, &config)).transpose()?;
        let (writer, tap) = new_tap(rate, device_channels, choice.channels.ears(device_channels));
        let input = open_stream(&device, &config, prod, writer, &failed)?;
        let source = Source::Device { _input: input, _silence: silence };
        Self::new(source, cons, tap, failed, rate, device_channels, choice.channels)
    }

    #[cfg(target_os = "linux")]
    fn open_pulse(choice: &InputChoice) -> Result<Self> {
        let (prod, cons) = new_buffer(pulse::SAMPLE_RATE, pulse::CHANNELS);
        let failed = Arc::new(AtomicBool::new(false));
        let ears = choice.channels.ears(pulse::CHANNELS);
        let (writer, tap) = new_tap(pulse::SAMPLE_RATE, pulse::CHANNELS, ears);
        let recorder = pulse::Recorder::start(choice.device(), prod, writer, Arc::clone(&failed))?;
        Self::new(
            Source::Pulse(recorder),
            cons,
            tap,
            failed,
            pulse::SAMPLE_RATE,
            pulse::CHANNELS,
            choice.channels,
        )
    }

    fn new(
        source: Source,
        cons: HeapCons<f32>,
        tap: Tap,
        failed: Arc<AtomicBool>,
        sample_rate: u32,
        device_channels: usize,
        channels: InputChannels,
    ) -> Result<Self> {
        let stereo = device_channels > 1 && channels == InputChannels::Stereo;
        let format = LiveFormat {
            sample_rate,
            channels: if stereo { 2 } else { 1 },
        };
        if device_channels == 0 || !format.is_supported() {
            return Err(anyhow!("Format d'entrée non pris en charge: {format:?}"));
        }
        Ok(Self {
            _source: source,
            cons,
            tap,
            failed,
            device_channels,
            channels,
            format,
            raw: vec![0.0; format.block_frames() * device_channels],
            last_block: Instant::now(),
        })
    }

    /// Son brut de l'entrée, pour l'écouter ici sans attendre un bloc.
    pub fn tap(&self) -> &Tap {
        &self.tap
    }

    pub fn format(&self) -> LiveFormat {
        self.format
    }

    /// Attend au plus un bloc environ. `false` si aucun bloc complet n'est encore arrivé.
    pub fn read_block(&mut self, block: &mut Vec<f32>) -> Result<bool> {
        if self.cons.occupied_len() < self.raw.len() {
            if self.failed.load(Ordering::Relaxed) || self.last_block.elapsed() > DEAD_INPUT_TIMEOUT {
                return Err(anyhow!("L'entrée ne répond plus"));
            }
            std::thread::sleep(POLL_INTERVAL);
            return Ok(false);
        }
        self.last_block = Instant::now();
        self.cons.pop_slice(&mut self.raw);
        pick_channels(&self.raw, self.device_channels, self.channels, block);
        Ok(true)
    }
}

/// Une seconde de son : de quoi absorber un ralentissement de l'ordinateur.
fn new_buffer(sample_rate: u32, channels: usize) -> (HeapProd<f32>, HeapCons<f32>) {
    HeapRb::new((sample_rate as usize * channels).max(1)).split()
}

/// Garde les voies choisies. Au-delà de deux voies, seules les deux premières servent.
fn pick_channels(raw: &[f32], device_channels: usize, channels: InputChannels, block: &mut Vec<f32>) {
    block.clear();
    let frames = raw.chunks_exact(device_channels);
    match channels {
        InputChannels::Stereo if device_channels > 1 => {
            block.extend(frames.flat_map(|frame| [frame[0], frame[1]]));
        }
        InputChannels::Right if device_channels > 1 => block.extend(frames.map(|frame| frame[1])),
        _ => block.extend(frames.map(|frame| frame[0])),
    }
}

fn open_stream(
    device: &Device,
    config: &SupportedStreamConfig,
    prod: HeapProd<f32>,
    tap: TapWriter,
    failed: &Arc<AtomicBool>,
) -> Result<Stream> {
    fn build<T: SizedSample>(
        device: &Device,
        config: &StreamConfig,
        mut prod: HeapProd<f32>,
        mut tap: TapWriter,
        failed: Arc<AtomicBool>,
    ) -> Result<Stream, cpal::BuildStreamError>
    where
        f32: FromSample<T>,
    {
        let channels = usize::from(config.channels).max(1);
        device.build_input_stream(
            config,
            move |data: &[T], _| {
                // Tampon plein : on jette des instants entiers, sinon les voies s'échangeraient.
                let room = prod.vacant_len() / channels * channels;
                prod.push_iter(data.iter().take(room).map(|s| f32::from_sample(*s)));
                tap.write(data.iter().map(|s| f32::from_sample(*s)));
            },
            move |err| {
                tracing::warn!("Erreur de l'entrée son: {err}");
                if matches!(err, cpal::StreamError::DeviceNotAvailable) {
                    failed.store(true, Ordering::Relaxed);
                }
            },
            None,
        )
    }

    let failed = Arc::clone(failed);
    let stream_config = config.config();
    let stream = match config.sample_format() {
        SampleFormat::F32 => build::<f32>(device, &stream_config, prod, tap, failed),
        SampleFormat::I32 => build::<i32>(device, &stream_config, prod, tap, failed),
        SampleFormat::I16 => build::<i16>(device, &stream_config, prod, tap, failed),
        SampleFormat::U16 => build::<u16>(device, &stream_config, prod, tap, failed),
        SampleFormat::U8 => build::<u8>(device, &stream_config, prod, tap, failed),
        other => return Err(anyhow!("Format d'entrée non pris en charge: {other:?}")),
    }?;
    stream.play()?;
    Ok(stream)
}

fn play_silence(device: &Device, config: &SupportedStreamConfig) -> Result<Stream> {
    let stream = device.build_output_stream_raw(
        &config.config(),
        config.sample_format(),
        |data, _| {
            // Zéro est le silence des formats signés, les seuls que Windows utilise en partage.
            data.bytes_mut().fill(0);
        },
        |err| tracing::debug!("Flux silencieux interrompu: {err}"),
        None,
    )?;
    stream.play()?;
    Ok(stream)
}

/// Niveau d'un bloc : son échantillon le plus fort, entre 0 et 1.
pub fn peak(block: &[f32]) -> f32 {
    block.iter().fold(0.0_f32, |max, s| max.max(s.abs())).min(1.0)
}

/// PipeWire et PulseAudio : leurs entrées ont des noms lisibles, et le son de l'ordinateur en est
/// une. ALSA, seul accessible à `cpal`, ne donne ni l'un ni l'autre.
#[cfg(target_os = "linux")]
mod pulse {
    use std::io::Read;
    use std::process::{Child, Command, Stdio};

    use super::*;

    pub const SAMPLE_RATE: u32 = 48_000;
    pub const CHANNELS: usize = 2;

    fn command(name: &str) -> Command {
        let mut command = Command::new(name);
        // Les réponses de `pactl` sont traduites sans cela.
        command.env("LC_ALL", "C").stdin(Stdio::null()).stderr(Stdio::null());
        // L'AppImage impose ses bibliothèques, qui casseraient un programme extérieur.
        if std::env::var_os("APPIMAGE").is_some() {
            command.env_remove("LD_LIBRARY_PATH").env_remove("LD_PRELOAD");
        }
        command
    }

    fn pactl(args: &[&str]) -> Option<String> {
        let output = command("pactl").args(args).output().ok()?;
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        output.status.success().then_some(text)
    }

    pub fn is_available() -> bool {
        let has_recorder = command("parec").arg("--version").stdout(Stdio::null()).status();
        has_recorder.is_ok_and(|status| status.success()) && pactl(&["info"]).is_some()
    }

    pub fn list_inputs() -> Option<Vec<AudioDeviceInfo>> {
        if !is_available() {
            return None;
        }
        let info = pactl(&["info"])?;
        let default = info.lines().find_map(|l| l.strip_prefix("Default Source: "));
        Some(inputs_from(&pactl(&["list", "sources"])?, default))
    }

    /// Lit la réponse de `pactl list sources`. Les « moniteurs » rejouent une sortie : celui de la
    /// sortie par défaut suffit, sous le nom « Son de l'ordinateur ».
    pub fn inputs_from(sources: &str, default: Option<&str>) -> Vec<AudioDeviceInfo> {
        let mut inputs = Vec::new();
        let mut has_monitor = false;
        let mut name = None;
        for line in sources.lines().map(str::trim) {
            if let Some(found) = line.strip_prefix("Name: ") {
                name = Some(found);
            } else if let Some(label) = line.strip_prefix("Description: ") {
                match name.take() {
                    Some(id) if id.ends_with(".monitor") => has_monitor = true,
                    Some(id) => {
                        if Some(id) == default {
                            inputs.insert(0, input_info(DEFAULT_INPUT, format!("Par défaut ({label})")));
                        }
                        inputs.push(input_info(id, label.to_string()));
                    }
                    None => {}
                }
            }
        }
        if has_monitor {
            let after_default = usize::from(inputs.first().is_some_and(|i| i.is_default));
            inputs.insert(after_default, input_info(COMPUTER_SOUND, "Son de l'ordinateur".to_string()));
        }
        inputs
    }

    /// `parec` en cours d'exécution, arrêté quand la capture se ferme.
    pub struct Recorder {
        process: Child,
    }

    impl Recorder {
        pub fn start(device: &str, mut prod: HeapProd<f32>, mut tap: TapWriter, failed: Arc<AtomicBool>) -> Result<Self> {
            let device = match device {
                DEFAULT_INPUT => "@DEFAULT_SOURCE@",
                COMPUTER_SOUND => "@DEFAULT_MONITOR@",
                name => name,
            };
            let mut process = command("parec")
                .arg(format!("--device={device}"))
                .arg(format!("--rate={SAMPLE_RATE}"))
                .arg(format!("--channels={CHANNELS}"))
                .args(["--format=float32le", "--latency-msec=10", "--raw"])
                .args(["--client-name=Your music sucks", "--stream-name=Live"])
                .stdout(Stdio::piped())
                .spawn()?;
            let mut output = process.stdout.take().ok_or_else(|| anyhow!("Sortie de parec absente"))?;
            let recorder = Self { process };
            std::thread::Builder::new()
                .name("live-parec".to_string())
                .spawn(move || {
                    const FRAME_BYTES: usize = CHANNELS * 4;
                    let mut bytes = [0u8; 4_096 * FRAME_BYTES];
                    let mut filled = 0;
                    while let Ok(read @ 1..) = output.read(&mut bytes[filled..]) {
                        filled += read;
                        // Instants entiers seulement : le reste attend la lecture suivante.
                        let whole = filled / FRAME_BYTES * FRAME_BYTES;
                        let room = prod.vacant_len() / CHANNELS * CHANNELS;
                        let samples = bytes[..whole].chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
                        prod.push_iter(samples.clone().take(room));
                        tap.write(samples);
                        bytes.copy_within(whole..filled, 0);
                        filled -= whole;
                    }
                    failed.store(true, Ordering::Relaxed);
                })?;
            Ok(recorder)
        }
    }

    impl Drop for Recorder {
        fn drop(&mut self) {
            let _ = self.process.kill();
            let _ = self.process.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_guitar_on_one_side_can_be_heard_on_both() {
        let raw = [0.1, 0.2, 0.9, 0.3, 0.4, 0.9];
        let picked = |channels| {
            let mut block = vec![7.0];
            pick_channels(&raw, 3, channels, &mut block);
            block
        };
        assert_eq!(picked(InputChannels::Stereo), [0.1, 0.2, 0.3, 0.4]);
        assert_eq!(picked(InputChannels::Left), [0.1, 0.3]);
        assert_eq!(picked(InputChannels::Right), [0.2, 0.4]);
        // Un micro n'a qu'une voie, quel que soit le choix.
        let mut block = Vec::new();
        pick_channels(&[0.5, 0.6], 1, InputChannels::Right, &mut block);
        assert_eq!(block, [0.5, 0.6]);
    }

    #[test]
    fn peak_ignores_invalid_samples() {
        assert_eq!(peak(&[0.1, -0.5, f32::NAN]), 0.5);
        assert_eq!(peak(&[3.0]), 1.0);
        assert_eq!(peak(&[]), 0.0);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn pulse_inputs_have_readable_names_and_a_single_monitor() {
        let sources = "Source #1\n\tState: SUSPENDED\n\tName: alsa_output.pci.monitor\n\
            \tDescription: Monitor of Built-in Audio\n\tProperties:\n\t\tdevice.description = \"x\"\n\
            Source #2\n\tName: alsa_output.usb.monitor\n\tDescription: Monitor of Scarlett\n\
            Source #3\n\tName: alsa_input.pci\n\tDescription: Built-in Audio\n\
            Source #4\n\tName: alsa_input.usb\n\tDescription: Scarlett 2i2 USB\n";
        let inputs = pulse::inputs_from(sources, Some("alsa_input.usb"));
        let shown: Vec<_> = inputs.iter().map(|i| (i.id.as_str(), i.name.as_str())).collect();
        assert_eq!(
            shown,
            [
                (DEFAULT_INPUT, "Par défaut (Scarlett 2i2 USB)"),
                (COMPUTER_SOUND, "Son de l'ordinateur"),
                ("alsa_input.pci", "Built-in Audio"),
                ("alsa_input.usb", "Scarlett 2i2 USB"),
            ]
        );
        assert!(pulse::inputs_from("", None).is_empty());
    }
}
