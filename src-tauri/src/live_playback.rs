//! Lecture d'un direct reçu : décodage, réserve contre les à-coups du réseau, et rattrapage de
//! l'écart entre l'horloge de la carte son distante et celle d'ici.
//!
//! À fréquence égale, les échantillons passent sans aucune modification.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, PoisonError};
use std::time::Duration;

use ringbuf::traits::{Observer, Producer};
use ringbuf::HeapProd;
use rubato::{Resampler, SincFixedIn};

use crate::audio_decode::{new_resampler, remap_channels, DecodeSignals};
use crate::live::LivePacket;
use crate::live_codec::{LiveDecoder, LiveFormat, BLOCKS_PER_SEC};

const BLOCK_MS: usize = 1_000 / BLOCKS_PER_SEC as usize;
/// Réserve de son de départ, qui fixe l'essentiel du retard du direct.
const START_RESERVE_MS: usize = 400;
/// Ajout à la réserve après chaque trou, pour une connexion irrégulière.
const RESERVE_STEP_MS: usize = 200;
const MAX_RESERVE_MS: usize = 1_600;
/// Durée de son que peut contenir le tampon de lecture.
pub const LIVE_BUFFER_MS: usize = 3_000;
/// Rythme auquel la réserve est comparée à sa cible.
const REVIEW_BLOCKS: u32 = 250;
/// Premier contrôle après un départ : une sortie son lente à démarrer laisse trop de réserve.
const FIRST_REVIEW_BLOCKS: u32 = 25;
/// Écart toléré avant de raccourcir ou d'allonger un bloc.
const TOLERANCE_MS: usize = 80;
/// Écart au-delà duquel on saute directement au direct.
const JUMP_MS: usize = 500;
/// Blocs en attente entre le réseau et le moteur audio.
const PENDING_PACKETS: usize = 128;

/// Flux d'un direct. Le moteur audio peut le reprendre s'il rouvre la sortie son.
#[derive(Clone)]
pub struct LiveFeed(Arc<Mutex<mpsc::Receiver<LivePacket>>>);

impl LiveFeed {
    pub fn new() -> (mpsc::SyncSender<LivePacket>, Self) {
        let (sender, receiver) = mpsc::sync_channel(PENDING_PACKETS);
        (sender, Self(Arc::new(Mutex::new(receiver))))
    }
}

/// Correction à appliquer pour garder la réserve près de sa cible.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Correction {
    None,
    /// Retire un demi-bloc.
    Shorten,
    /// Répète un demi-bloc.
    Lengthen,
    /// Saute ce nombre de millisecondes.
    Jump(usize),
}

/// Surveille la réserve de son. Les durées sont en millisecondes.
struct Reserve {
    target: usize,
    /// Plus petite réserve vue depuis le dernier contrôle : insensible aux arrivées par paquets.
    lowest: usize,
    blocks: u32,
    just_started: bool,
}

impl Reserve {
    fn new() -> Self {
        Self {
            target: START_RESERVE_MS,
            lowest: usize::MAX,
            blocks: 0,
            just_started: true,
        }
    }

    fn restart(&mut self) {
        self.lowest = usize::MAX;
        self.blocks = 0;
    }

    fn grow(&mut self) {
        self.target = (self.target + RESERVE_STEP_MS).min(MAX_RESERVE_MS);
        self.just_started = true;
        self.restart();
    }

    /// À appeler avant d'ajouter chaque bloc.
    fn review(&mut self, reserve: usize) -> Correction {
        self.lowest = self.lowest.min(reserve);
        self.blocks += 1;
        let wait = if self.just_started { FIRST_REVIEW_BLOCKS } else { REVIEW_BLOCKS };
        if self.blocks < wait {
            return Correction::None;
        }
        let lowest = self.lowest;
        self.restart();
        let tolerated = if std::mem::take(&mut self.just_started) { TOLERANCE_MS } else { JUMP_MS };
        if lowest > self.target + tolerated {
            Correction::Jump(lowest - self.target)
        } else if lowest > self.target + TOLERANCE_MS {
            Correction::Shorten
        } else if lowest + TOLERANCE_MS < self.target {
            Correction::Lengthen
        } else {
            Correction::None
        }
    }
}

/// Raccourcit ou allonge un bloc d'un demi-bloc par un fondu, sans rupture avec ses voisins.
fn stretch(block: &mut Vec<f32>, channels: usize, longer: bool) {
    let half = block.len() / channels / 2 * channels;
    if half == 0 {
        return;
    }
    let fade = |from: &[f32], to: &[f32]| -> Vec<f32> {
        let frames = (half / channels) as f32;
        from.iter()
            .zip(to)
            .enumerate()
            .map(|(i, (a, b))| {
                let t = ((i / channels) as f32 + 0.5) / frames;
                a * (1.0 - t) + b * t
            })
            .collect()
    };
    let (first, second) = (&block[..half], &block[half..2 * half]);
    if longer {
        let middle = fade(second, first);
        block.splice(half..half, middle);
    } else {
        let merged = fade(first, second);
        block.splice(..2 * half, merged);
    }
}

/// Transforme les blocs reçus en son au format de la sortie.
struct Converter {
    decoder: LiveDecoder,
    format: LiveFormat,
    resampler: Option<SincFixedIn<f32>>,
    remapped: Vec<f32>,
}

impl Converter {
    fn new(format: LiveFormat, sample_rate: u32, channels: usize) -> anyhow::Result<Self> {
        let resampler = (format.sample_rate != sample_rate)
            .then(|| new_resampler(format.sample_rate, sample_rate, format.block_frames(), channels))
            .transpose()?;
        Ok(Self {
            decoder: LiveDecoder::new(format)?,
            format,
            resampler,
            remapped: Vec::new(),
        })
    }

    fn convert(&mut self, sound: Vec<u8>, channels: usize, out: &mut Vec<f32>) -> anyhow::Result<()> {
        let samples = self.decoder.decode(sound)?;
        remap_channels(samples, self.format.channels, channels, &mut self.remapped);
        out.clear();
        let Some(resampler) = &mut self.resampler else {
            out.extend_from_slice(&self.remapped);
            return Ok(());
        };
        let planar: Vec<Vec<f32>> = (0..channels)
            .map(|c| self.remapped.iter().skip(c).step_by(channels).copied().collect())
            .collect();
        let resampled = resampler.process(&planar, None)?;
        let frames = resampled.first().map_or(0, Vec::len);
        out.extend((0..frames).flat_map(|f| resampled.iter().map(move |channel| channel[f])));
        Ok(())
    }
}

/// Alimente la sortie son avec le direct, jusqu'à `stop`.
pub fn run_live_loop(
    feed: &LiveFeed,
    sample_rate: u32,
    channels: usize,
    mut prod: HeapProd<f32>,
    stop: &AtomicBool,
    signals: &DecodeSignals,
) {
    let packets = feed.0.lock().unwrap_or_else(PoisonError::into_inner);
    let samples_per_ms = (sample_rate as usize * channels / 1_000).max(1);
    let mut converter: Option<Converter> = None;
    let mut reserve = Reserve::new();
    let mut to_skip = 0usize;
    let mut sound = Vec::new();
    signals.buffering.store(true, Ordering::Release);

    let mut waiting = VecDeque::new();
    // Une sortie son peut mettre plus d'une seconde à démarrer : rien ne sert d'accumuler avant.
    while !signals.output_started.load(Ordering::Relaxed) && !stop.load(Ordering::Relaxed) {
        match packets.recv_timeout(Duration::from_millis(20)) {
            Ok(packet) => waiting.push_back(packet),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => std::thread::sleep(Duration::from_millis(20)),
        }
        if waiting.len() > PENDING_PACKETS {
            let oldest = waiting.iter().position(|p| matches!(p, LivePacket::Sound(_)));
            oldest.and_then(|i| waiting.remove(i));
        }
    }
    while !stop.load(Ordering::Relaxed) {
        let packet = match waiting.pop_front() {
            Some(packet) => Ok(packet),
            None => packets.recv_timeout(Duration::from_millis(20)),
        };
        let stored = prod.occupied_len() / samples_per_ms;
        // Réserve vide : on se tait le temps d'en refaire une, plutôt que de hacher le son.
        if stored == 0 && !signals.buffering.swap(true, Ordering::AcqRel) {
            reserve.grow();
        }
        // Du son a pu s'accumuler pendant l'ouverture de la sortie ou une coupure : on le saute
        // avant de commencer, sans quoi ce retard resterait.
        if signals.buffering.load(Ordering::Relaxed) {
            waiting.extend(packets.try_iter());
            let queued = waiting.iter().filter(|p| matches!(p, LivePacket::Sound(_))).count();
            let is_late = stored + queued * BLOCK_MS > reserve.target;
            if is_late && matches!(packet, Ok(LivePacket::Sound(_))) {
                continue;
            }
        }
        match packet {
            Ok(LivePacket::Format(format)) => match Converter::new(format, sample_rate, channels) {
                Ok(new) => converter = Some(new),
                Err(err) => tracing::warn!("Direct illisible: {err:#}"),
            },
            Ok(LivePacket::Sound(coded)) => {
                let Some(converter) = &mut converter else {
                    continue;
                };
                if let Err(err) = converter.convert(coded, channels, &mut sound) {
                    tracing::debug!("Bloc du direct ignoré: {err:#}");
                    continue;
                }
                if to_skip > 0 {
                    to_skip = to_skip.saturating_sub(sound.len() / samples_per_ms);
                    continue;
                }
                if !signals.buffering.load(Ordering::Relaxed) {
                    match reserve.review(stored) {
                        Correction::None => {}
                        Correction::Shorten => stretch(&mut sound, channels, false),
                        Correction::Lengthen => stretch(&mut sound, channels, true),
                        Correction::Jump(ms) => to_skip = ms,
                    }
                }
                // Un bloc entier ou rien : un bloc coupé échangerait les voies.
                if prod.vacant_len() >= sound.len() {
                    prod.push_slice(&sound);
                }
                if prod.occupied_len() / samples_per_ms >= reserve.target {
                    signals.buffering.store(false, Ordering::Release);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            // Plus rien n'arrivera, mais ce qui est en réserve reste à jouer.
            Err(mpsc::RecvTimeoutError::Disconnected) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live_codec::{LiveEncoder, FULL_BITS};
    use ringbuf::traits::{Consumer, Split};
    use ringbuf::HeapRb;

    #[test]
    fn stretching_keeps_the_edges_and_changes_only_the_length() {
        let block: Vec<f32> = (0..960).flat_map(|i| [i as f32, -(i as f32)]).collect();
        let (mut shorter, mut longer) = (block.clone(), block.clone());
        stretch(&mut shorter, 2, false);
        stretch(&mut longer, 2, true);
        assert_eq!((shorter.len(), longer.len()), (960, 2_880));
        for changed in [&shorter, &longer] {
            // Une rampe : le début et la fin rejoignent les blocs voisins à un échantillon près.
            assert!((changed[0] - block[0]).abs() < 1.0);
            assert!((changed[changed.len() - 2] - block[block.len() - 2]).abs() < 1.0);
            assert!(changed.chunks_exact(2).all(|frame| frame[0] == -frame[1]), "voies échangées");
        }
        stretch(&mut Vec::new(), 2, true);
    }

    #[test]
    fn reserve_corrects_a_clock_drift_and_ignores_bursts() {
        let mut reserve = Reserve::new();
        // Au départ, un retard modéré est rattrapé d'un coup et sans attendre.
        let start: Vec<_> = (0..FIRST_REVIEW_BLOCKS).map(|_| reserve.review(START_RESERVE_MS + 300)).collect();
        assert_eq!(start.last(), Some(&Correction::Jump(300)));
        let mut review = |lowest: usize| {
            // Arrivées par paquets : la réserve monte et descend, seul son creux compte.
            (0..REVIEW_BLOCKS)
                .map(|i| reserve.review(lowest + (i as usize % 5) * 60))
                .filter(|c| *c != Correction::None)
                .collect::<Vec<_>>()
        };
        assert_eq!(review(START_RESERVE_MS), []);
        assert_eq!(review(START_RESERVE_MS + 100), [Correction::Shorten]);
        assert_eq!(review(START_RESERVE_MS - 100), [Correction::Lengthen]);
        assert_eq!(review(START_RESERVE_MS + 900), [Correction::Jump(900)]);
    }

    /// Donne à la boucle des blocs déjà en attente et retourne ce qu'une sortie son en lirait.
    fn play(sample_rate: u32, sent: &[Vec<f32>], format: LiveFormat) -> Vec<f32> {
        let (packets, feed) = LiveFeed::new();
        let (prod, mut cons) = HeapRb::<f32>::new(sample_rate as usize * 2 * LIVE_BUFFER_MS / 1_000).split();
        let signals = Arc::new(DecodeSignals::default());
        signals.output_started.store(true, Ordering::Relaxed);
        let stop = Arc::new(AtomicBool::new(false));
        let mut encoder = LiveEncoder::new(format, FULL_BITS).expect("codeur");
        packets.send(LivePacket::Format(format)).expect("format");
        // Un bloc illisible non plus.
        packets.send(LivePacket::Sound(vec![1, 2, 3])).expect("bloc");
        for block in sent {
            packets.send(LivePacket::Sound(encoder.encode(block).expect("codage"))).expect("bloc");
        }
        // La fin du flux ne doit rien casser.
        drop(packets);
        let playing = {
            let (signals, stop) = (Arc::clone(&signals), Arc::clone(&stop));
            std::thread::spawn(move || run_live_loop(&feed, sample_rate, 2, prod, &stop, &signals))
        };
        std::thread::sleep(Duration::from_millis(300));
        assert!(!signals.buffering.load(Ordering::Acquire), "réserve faite");
        let mut heard = vec![0.0; cons.occupied_len()];
        cons.pop_slice(&mut heard);
        std::thread::sleep(Duration::from_millis(60));
        assert!(signals.buffering.load(Ordering::Acquire), "réserve vide non vue");
        stop.store(true, Ordering::Relaxed);
        playing.join().expect("boucle");
        heard
    }

    fn sine(format: LiveFormat, blocks: usize) -> Vec<Vec<f32>> {
        let frames = format.block_frames();
        (0..blocks)
            .map(|b| {
                (0..frames)
                    .flat_map(|i| {
                        let t = (b * frames + i) as f32 / format.sample_rate as f32;
                        let s = ((t * 440.0 * std::f32::consts::TAU).sin() * 4_194_304.0).round() / 8_388_608.0;
                        std::iter::repeat_n(s, format.channels)
                    })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn same_rate_is_bit_exact_and_mono_reaches_both_ears() {
        let stereo = LiveFormat { sample_rate: 48_000, channels: 2 };
        let sent = sine(stereo, 40).concat();
        let heard = play(48_000, &sine(stereo, 40), stereo);
        assert!(sent.ends_with(&heard));
        // Le son accumulé avant le départ est sauté : il ne reste que la réserve.
        let heard_ms = heard.len() / 96;
        assert!((START_RESERVE_MS..=START_RESERVE_MS + BLOCK_MS).contains(&heard_ms), "{heard_ms} ms");

        let mono = LiveFormat { channels: 1, ..stereo };
        assert_eq!(play(48_000, &sine(mono, 40), mono), heard);
    }

    #[test]
    fn another_rate_is_resampled_without_changing_the_pitch() {
        let format = LiveFormat { sample_rate: 44_100, channels: 1 };
        let heard = play(48_000, &sine(format, 50), format);
        let left: Vec<f32> = heard.iter().step_by(2).copied().collect();
        let rising: Vec<_> = (1..left.len()).filter(|&i| left[i - 1] < 0.0 && left[i] >= 0.0).collect();
        let (first, last) = (rising[1], rising[rising.len() - 1]);
        let pitch = 48_000.0 * (rising.len() - 2) as f32 / (last - first) as f32;
        assert!((pitch - 440.0).abs() < 1.0, "{pitch} Hz au lieu de 440");
    }
}
