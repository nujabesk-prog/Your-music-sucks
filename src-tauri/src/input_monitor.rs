//! « M'entendre » : rejoue l'entrée son sur cet ordinateur avec le moins de retard possible.
//!
//! La carte son d'entrée remplit un petit tampon que la sortie vide directement, sans passer par
//! le réseau ni par les blocs du live. Ce qui part aux autres membres n'en dépend pas.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::{anyhow, Result};
use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{
    BufferSize, Device, FromSample, SampleFormat, SampleRate, SizedSample, Stream, StreamConfig,
    SupportedBufferSize, SupportedStreamConfig,
};
use ringbuf::traits::{Consumer, Observer, Producer, Split};
use ringbuf::{HeapCons, HeapProd, HeapRb};

use crate::audio::{find_output_device, sanitize_sample};

/// Tampons demandés à la sortie son, du plus court au plus long, avant celui qu'elle préfère.
const OUTPUT_BUFFERS_MS: [u32; 3] = [10, 20, 40];
/// Ce que peut contenir le tampon entre l'entrée et la sortie.
const TAP_MS: usize = 200;
/// Réserve qui absorbe l'irrégularité des deux cartes son ; elle grandit après chaque trou.
const START_RESERVE_MS: usize = 3;
const RESERVE_STEP_MS: usize = 3;
const MAX_RESERVE_MS: usize = 60;
/// Au-delà de cet excédent, on le saute au lieu de le rattraper en accélérant.
const JUMP_MS: usize = 20;
/// Accélération de rattrapage : 3 centièmes de demi-ton, inaudible.
const CATCH_UP: f64 = 1.002;
/// Contrôles de l'excédent par seconde.
const REVIEWS_PER_SEC: usize = 4;

/// Côté entrée : appelé par la carte son avec tout ce qu'elle capte.
pub struct TapWriter {
    prod: HeapProd<f32>,
    is_open: Arc<AtomicBool>,
    channels: usize,
}

impl TapWriter {
    pub fn write(&mut self, samples: impl Iterator<Item = f32>) {
        if self.is_open.load(Ordering::Relaxed) {
            let room = self.prod.vacant_len() / self.channels * self.channels;
            self.prod.push_iter(samples.take(room));
        }
    }
}

/// Côté écoute. Rien n'y entre tant qu'un [`Monitor`] n'est pas ouvert.
#[derive(Clone)]
pub struct Tap {
    cons: Arc<Mutex<HeapCons<f32>>>,
    is_open: Arc<AtomicBool>,
    sample_rate: u32,
    channels: usize,
    /// Voies à faire entendre à gauche et à droite.
    ears: [usize; 2],
}

pub fn new_tap(sample_rate: u32, channels: usize, ears: [usize; 2]) -> (TapWriter, Tap) {
    let channels = channels.max(1);
    let (prod, cons) =
        HeapRb::new(sample_rate as usize * TAP_MS / 1_000 * channels + channels).split();
    let is_open = Arc::new(AtomicBool::new(false));
    let writer = TapWriter {
        prod,
        is_open: Arc::clone(&is_open),
        channels,
    };
    let tap = Tap {
        cons: Arc::new(Mutex::new(cons)),
        is_open,
        sample_rate,
        channels,
        ears,
    };
    (writer, tap)
}

/// Écoute en cours. La détruire la coupe.
pub struct Monitor {
    _stream: Stream,
    is_open: Arc<AtomicBool>,
    failed: Arc<AtomicBool>,
}

impl Monitor {
    /// `volume` : niveau de lecture de l'app, en bits de `f32`.
    pub fn open(tap: &Tap, output: Option<&str>, volume: Arc<AtomicU32>) -> Result<Self> {
        let device = find_output_device(output)?;
        let supported = output_config(&device, tap.sample_rate)?;
        let config = supported.config();
        let sized = |ms: u32| {
            // ALSA découpe ce tampon en quatre et refuse un compte qui ne tombe pas juste.
            let wanted = config.sample_rate.0 * ms / 1_000 / 4 * 4;
            let frames = match supported.buffer_size() {
                SupportedBufferSize::Range { min, max } => wanted.clamp(*min, (*max).max(*min)),
                SupportedBufferSize::Unknown => wanted,
            };
            StreamConfig {
                buffer_size: BufferSize::Fixed(frames),
                ..config.clone()
            }
        };
        let failed = Arc::new(AtomicBool::new(false));
        tap.cons
            .lock()
            .map_err(|_| anyhow!("Écoute interrompue"))?
            .clear();
        let build = |config: &StreamConfig| {
            let reader = TapReader::new(tap, config.sample_rate.0, Arc::clone(&volume));
            build_stream(&device, config, supported.sample_format(), reader, &failed)
        };
        let short = OUTPUT_BUFFERS_MS
            .iter()
            .find_map(|ms| build(&sized(*ms)).ok());
        let stream = short.map_or_else(|| build(&config), Ok)?;
        tap.is_open.store(true, Ordering::Relaxed);
        stream.play()?;
        Ok(Self {
            _stream: stream,
            is_open: Arc::clone(&tap.is_open),
            failed,
        })
    }

    pub fn has_failed(&self) -> bool {
        self.failed.load(Ordering::Relaxed)
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.is_open.store(false, Ordering::Relaxed);
    }
}

/// Format habituel de la sortie, à la fréquence de l'entrée si elle l'accepte : rien à convertir.
fn output_config(device: &Device, input_rate: u32) -> Result<SupportedStreamConfig> {
    let usual = device.default_output_config()?;
    let rate = SampleRate(input_rate);
    let same_rate = device
        .supported_output_configs()
        .into_iter()
        .flatten()
        .find(|range| {
            range.channels() == usual.channels()
                && range.sample_format() == usual.sample_format()
                && (range.min_sample_rate()..=range.max_sample_rate()).contains(&rate)
        });
    Ok(same_rate.map_or(usual, |range| range.with_sample_rate(rate)))
}

fn build_stream(
    device: &Device,
    config: &StreamConfig,
    sample_format: SampleFormat,
    reader: TapReader,
    failed: &Arc<AtomicBool>,
) -> Result<Stream> {
    fn build<T: SizedSample + FromSample<f32>>(
        device: &Device,
        config: &StreamConfig,
        mut reader: TapReader,
        failed: Arc<AtomicBool>,
    ) -> Result<Stream, cpal::BuildStreamError> {
        let channels = usize::from(config.channels).max(1);
        device.build_output_stream(
            config,
            move |out: &mut [T], _| reader.fill(out, channels),
            move |err| {
                tracing::warn!("Écoute de l'entrée interrompue: {err}");
                failed.store(true, Ordering::Relaxed);
            },
            None,
        )
    }

    let failed = Arc::clone(failed);
    Ok(match sample_format {
        SampleFormat::F32 => build::<f32>(device, config, reader, failed),
        SampleFormat::I32 => build::<i32>(device, config, reader, failed),
        SampleFormat::I16 => build::<i16>(device, config, reader, failed),
        SampleFormat::U16 => build::<u16>(device, config, reader, failed),
        other => return Err(anyhow!("Format de sortie non pris en charge: {other:?}")),
    }?)
}

/// Lit le tampon au rythme de la sortie. À fréquence égale, les échantillons sont inchangés.
struct TapReader {
    tap: Tap,
    volume: Arc<AtomicU32>,
    /// Instants d'entrée consommés par instant de sortie.
    step: f64,
    /// Quatre derniers instants lus : le son se calcule entre les deux du milieu.
    window: [[f32; 2]; 4],
    position: f64,
    speed: f64,
    reserve: usize,
    waiting: bool,
    /// Plus petit contenu du tampon depuis le dernier contrôle.
    lowest: usize,
    until_review: usize,
    review_every: usize,
}

impl TapReader {
    fn new(tap: &Tap, output_rate: u32, volume: Arc<AtomicU32>) -> Self {
        let review_every = (output_rate as usize / REVIEWS_PER_SEC).max(1);
        Self {
            step: f64::from(tap.sample_rate) / f64::from(output_rate.max(1)),
            tap: tap.clone(),
            volume,
            window: [[0.0; 2]; 4],
            position: 0.0,
            speed: 1.0,
            reserve: START_RESERVE_MS,
            waiting: true,
            lowest: usize::MAX,
            until_review: review_every,
            review_every,
        }
    }

    fn fill<T: SizedSample + FromSample<f32>>(&mut self, out: &mut [T], channels: usize) {
        let tap = self.tap.clone();
        // Jamais disputé : une seule écoute est ouverte à la fois.
        let Ok(mut cons) = tap.cons.try_lock() else {
            out.fill(T::from_sample(0.0));
            return;
        };
        let per_ms = tap.sample_rate as usize / 1_000;
        let needed = (out.len() / channels) as f64 * self.step;
        // On ne part qu'avec de quoi remplir ce tampon et la réserve.
        if self.waiting
            && cons.occupied_len() / tap.channels >= needed as usize + self.reserve * per_ms
        {
            self.waiting = false;
        }
        let gain = f32::from_bits(self.volume.load(Ordering::Relaxed)).clamp(0.0, 1.0);
        for frame in out.chunks_mut(channels) {
            let [left, right] = if self.waiting {
                [0.0; 2]
            } else {
                self.next_frame(&mut cons)
            };
            let mono = [(left + right) / 2.0];
            let ears = if channels == 1 {
                &mono[..]
            } else {
                &[left, right][..]
            };
            for (i, slot) in frame.iter_mut().enumerate() {
                let sample = ears.get(i).copied().unwrap_or(0.0);
                *slot = T::from_sample(sanitize_sample(sample * gain));
            }
        }
        if !self.waiting {
            self.review(&mut cons, out.len() / channels, per_ms);
        }
    }

    fn next_frame(&mut self, cons: &mut HeapCons<f32>) -> [f32; 2] {
        while self.position >= 1.0 {
            if cons.occupied_len() < self.tap.channels {
                // Trou : le son reprendra avec un peu plus de réserve.
                self.waiting = true;
                self.reserve = (self.reserve + RESERVE_STEP_MS).min(MAX_RESERVE_MS);
                self.lowest = usize::MAX;
                self.window = [[0.0; 2]; 4];
                return [0.0; 2];
            }
            let mut frame = [0.0; 2];
            for channel in 0..self.tap.channels {
                let sample = cons.try_pop().unwrap_or(0.0);
                for (ear, wanted) in frame.iter_mut().zip(self.tap.ears) {
                    if channel == wanted {
                        *ear = sample;
                    }
                }
            }
            self.window.rotate_left(1);
            self.window[3] = frame;
            self.position -= 1.0;
        }
        let at = self.position as f32;
        self.position += self.step * self.speed;
        let [a, b, c, d] = self.window;
        [0, 1].map(|ear| interpolate([a[ear], b[ear], c[ear], d[ear]], at))
    }

    /// Les deux cartes son n'ont pas la même horloge : l'excédent deviendrait du retard.
    fn review(&mut self, cons: &mut HeapCons<f32>, frames: usize, per_ms: usize) {
        self.lowest = self.lowest.min(cons.occupied_len() / self.tap.channels);
        self.until_review = self.until_review.saturating_sub(frames);
        if self.until_review > 0 {
            return;
        }
        self.until_review = self.review_every;
        let excess =
            std::mem::replace(&mut self.lowest, usize::MAX).saturating_sub(self.reserve * per_ms);
        self.speed = 1.0;
        if excess > JUMP_MS * per_ms {
            cons.skip(excess * self.tap.channels);
        } else if excess > per_ms {
            self.speed = CATCH_UP;
        } else {
            // Rien à rattraper : on revient sur un instant exact de l'entrée si les rythmes sont égaux.
            if self.step == 1.0 {
                self.position = self.position.round();
            }
        }
    }
}

/// Courbe de Hermite passant par `b` (`at` = 0) et `c` (`at` = 1).
fn interpolate([a, b, c, d]: [f32; 4], at: f32) -> f32 {
    if at == 0.0 {
        return b;
    }
    let slope_b = (c - a) / 2.0;
    let slope_c = (d - b) / 2.0;
    let cubic = 2.0 * (b - c) + slope_b + slope_c;
    let square = 3.0 * (c - b) - 2.0 * slope_b - slope_c;
    ((cubic * at + square) * at + slope_b) * at + b
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reader(tap: &Tap, output_rate: u32) -> TapReader {
        tap.is_open.store(true, Ordering::Relaxed);
        TapReader::new(
            tap,
            output_rate,
            Arc::new(AtomicU32::new(1.0_f32.to_bits())),
        )
    }

    /// Fait tourner l'entrée et la sortie par blocs, et retourne ce qui est entendu à gauche.
    fn run(
        input_rate: usize,
        output_rate: usize,
        input_frames: usize,
        seconds: usize,
    ) -> (Vec<f32>, usize) {
        let (mut writer, tap) = new_tap(48_000, 1, [0, 0]);
        let mut reader = reader(&tap, 48_000);
        let (mut heard, mut sent, mut asked) = (Vec::new(), 0, 0);
        while asked < output_rate * seconds {
            while sent * output_rate <= asked * input_rate {
                writer.write((sent..sent + input_frames).map(|i| (i as f32 * 0.05).sin() * 0.5));
                sent += input_frames;
            }
            let mut out = [0.0_f32; 480 * 2];
            reader.fill(&mut out, 2);
            heard.extend(out.iter().step_by(2));
            asked += 480;
        }
        let left = tap.cons.lock().expect("tampon").occupied_len();
        (heard, left)
    }

    #[test]
    fn the_same_clock_is_bit_exact_once_the_excess_is_gone() {
        let (heard, left) = run(48_000, 48_000, 480, 12);
        let start = heard.iter().position(|s| *s != 0.0).expect("son");
        assert!(start < 48 * 25, "départ après {} ms", start / 48);
        assert!(left < 48 * 15, "{} ms en attente", left / 48);
        let end = &heard[heard.len() - 4_800..];
        let sent = |i: usize| (i as f32 * 0.05).sin() * 0.5;
        let is_exact = |first: usize| end.iter().enumerate().all(|(i, s)| *s == sent(first + i));
        assert!((48_000 * 11..48_000 * 12).any(is_exact));
    }

    #[test]
    fn a_faster_or_slower_input_never_adds_delay() {
        for input_rate in [48_020, 47_980] {
            let (heard, left) = run(input_rate, 48_000, 240, 60);
            assert!(left < 48 * 30, "{} ms de retard", left / 48);
            let silent = heard[48_000..]
                .windows(48)
                .filter(|w| w.iter().all(|s| *s == 0.0))
                .count();
            assert!(silent < 48 * 100, "{silent} instants muets");
        }
    }

    #[test]
    fn each_ear_hears_its_channel_and_a_closed_tap_stays_empty() {
        let (mut writer, tap) = new_tap(1_000, 3, [1, 1]);
        writer.write([0.1; 9].into_iter());
        assert_eq!(tap.cons.lock().expect("tampon").occupied_len(), 0);
        let mut reader = reader(&tap, 1_000);
        writer.write([0.1, 0.2, 0.3].into_iter().cycle().take(60));
        let mut out = [0.0_f32; 16];
        reader.fill(&mut out, 2);
        assert_eq!(out[14..], [0.2, 0.2]);
        reader.volume.store(0.5_f32.to_bits(), Ordering::Relaxed);
        reader.fill(&mut out[..2], 2);
        assert_eq!(out[..2], [0.1, 0.1]);
    }

    #[test]
    fn interpolation_follows_a_line_and_its_ends() {
        assert_eq!(interpolate([1.0, 2.0, 3.0, 4.0], 0.0), 2.0);
        assert!((interpolate([1.0, 2.0, 3.0, 4.0], 0.25) - 2.25).abs() < 1e-6);
        assert!((interpolate([0.0, 5.0, 1.0, 7.0], 1.0) - 1.0).abs() < 1e-6);
    }
}
