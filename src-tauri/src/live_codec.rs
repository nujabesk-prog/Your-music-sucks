//! Son d'un direct : blocs FLAC de 20 ms, codés chez la personne en live et décodés chez les autres.
//!
//! Chaque bloc se décode seul : un bloc perdu ne gêne pas les suivants.

use anyhow::{anyhow, Result};
use flacenc::bitsink::ByteSink;
use flacenc::component::{BitRepr, StreamInfo};
use flacenc::config::Encoder;
use flacenc::error::{Verified, Verify};
use flacenc::source::{Fill, FrameBuf};
use serde::{Deserialize, Serialize};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CodecParameters, Decoder, DecoderOptions, CODEC_TYPE_FLAC};
use symphonia::core::formats::Packet;

/// Blocs par seconde.
pub const BLOCKS_PER_SEC: u32 = 50;
/// Profondeur normale, exacte pour toute carte son de 16 ou 24 bits.
pub const FULL_BITS: u32 = 24;
/// Profondeur envoyée à un auditeur dont la connexion ne suit pas.
pub const LIGHT_BITS: u32 = 16;

/// Format du son d'un direct. Il peut changer si la personne en live change d'entrée.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveFormat {
    pub sample_rate: u32,
    pub channels: usize,
}

impl LiveFormat {
    /// Vrai pour un format que l'app sait coder ; à vérifier sur tout format reçu.
    pub fn is_supported(self) -> bool {
        (8_000..=96_000).contains(&self.sample_rate) && (1..=2).contains(&self.channels)
    }

    pub fn block_frames(self) -> usize {
        (self.sample_rate / BLOCKS_PER_SEC) as usize
    }
}

/// Codeur d'une profondeur donnée.
pub struct LiveEncoder {
    config: Verified<Encoder>,
    bits: u32,
    info: StreamInfo,
    light_info: StreamInfo,
    frame: FrameBuf,
    samples: Vec<i32>,
    max: f32,
}

impl LiveEncoder {
    pub fn new(format: LiveFormat, bits: u32) -> Result<Self> {
        if !format.is_supported() {
            return Err(anyhow!("Format de direct non pris en charge: {format:?}"));
        }
        let mut config = Encoder::default();
        config.multithread = false;
        config.block_size = format.block_frames();
        let info = |bits: u32| {
            StreamInfo::new(format.sample_rate as usize, format.channels, bits as usize)
                .map_err(|e| anyhow!("Format FLAC refusé: {e}"))
        };
        Ok(Self {
            config: config
                .into_verified()
                .map_err(|(_, e)| anyhow!("Réglages FLAC refusés: {e}"))?,
            bits,
            info: info(bits)?,
            light_info: info(LIGHT_BITS)?,
            frame: FrameBuf::with_size(format.channels, format.block_frames())
                .map_err(|e| anyhow!("Bloc FLAC refusé: {e}"))?,
            samples: Vec::new(),
            max: (1u32 << (bits - 1)) as f32,
        })
    }

    /// Code un bloc entrelacé de `LiveFormat::block_frames` échantillons par canal.
    pub fn encode(&mut self, block: &[f32]) -> Result<Vec<u8>> {
        let max = self.max;
        self.samples.clear();
        // `as` ramène NaN à zéro.
        self.samples
            .extend(block.iter().map(|s| (s * max).round().clamp(-max, max - 1.0) as i32));
        // Une source de 16 bits garde ses bits exacts en 16 : inutile d'envoyer des zéros.
        let unused = self.bits - LIGHT_BITS.min(self.bits);
        let is_light = self.samples.iter().all(|s| s.trailing_zeros() >= unused);
        if is_light {
            self.samples.iter_mut().for_each(|s| *s >>= unused);
        }
        let info = if is_light { &self.light_info } else { &self.info };
        self.frame
            .fill_interleaved(&self.samples)
            .map_err(|e| anyhow!("Bloc FLAC invalide: {e}"))?;
        let frame = flacenc::encode_fixed_size_frame(&self.config, &self.frame, 0, info)
            .map_err(|e| anyhow!("Codage FLAC échoué: {e}"))?;
        let mut sink = ByteSink::with_capacity(frame.count_bits());
        frame
            .write(&mut sink)
            .map_err(|e| anyhow!("Écriture FLAC échouée: {e}"))?;
        Ok(sink.into_inner())
    }
}

/// Décodeur des blocs d'un format, quelle que soit leur profondeur.
pub struct LiveDecoder {
    decoder: symphonia::default::codecs::FlacDecoder,
    format: LiveFormat,
    samples: SampleBuffer<f32>,
}

impl LiveDecoder {
    pub fn new(format: LiveFormat) -> Result<Self> {
        if !format.is_supported() {
            return Err(anyhow!("Format de direct non pris en charge: {format:?}"));
        }
        let mut params = CodecParameters::new();
        params
            .for_codec(CODEC_TYPE_FLAC)
            .with_extra_data(stream_info_block(format));
        let decoder = symphonia::default::codecs::FlacDecoder::try_new(&params, &DecoderOptions::default())
            .map_err(|e| anyhow!("Décodeur FLAC indisponible: {e}"))?;
        let spec = symphonia::core::audio::SignalSpec::new_with_layout(
            format.sample_rate,
            if format.channels == 1 {
                symphonia::core::audio::Layout::Mono
            } else {
                symphonia::core::audio::Layout::Stereo
            },
        );
        Ok(Self {
            decoder,
            format,
            samples: SampleBuffer::new(format.block_frames() as u64, spec),
        })
    }

    /// Décode un bloc reçu. Un bloc d'une autre taille ou d'un autre format est refusé.
    pub fn decode(&mut self, block: Vec<u8>) -> Result<&[f32]> {
        // Quatre bits de l'en-tête FLAC : 0 en mono, 1 ou 8 à 10 en stéréo.
        let channels = match block.get(3).map(|byte| byte >> 4) {
            Some(0) => 1,
            Some(1 | 8..=10) => 2,
            _ => 0,
        };
        if channels != self.format.channels {
            return Err(anyhow!("Bloc d'un format inattendu."));
        }
        let packet = Packet::new_from_boxed_slice(0, 0, 0, block.into_boxed_slice());
        let decoded = self
            .decoder
            .decode(&packet)
            .map_err(|e| anyhow!("Bloc illisible: {e}"))?;
        if decoded.frames() != self.format.block_frames() {
            return Err(anyhow!("Bloc d'un format inattendu."));
        }
        self.samples.copy_interleaved_ref(decoded);
        Ok(self.samples.samples())
    }
}

/// En-tête `STREAMINFO`, que le décodeur demande avant le premier bloc.
fn stream_info_block(format: LiveFormat) -> Box<[u8]> {
    let frames = format.block_frames() as u16;
    let mut block = Vec::with_capacity(34);
    block.extend(frames.to_be_bytes());
    block.extend(frames.to_be_bytes());
    // Tailles minimale et maximale des blocs codés : inconnues.
    block.extend([0; 6]);
    // 20 bits de fréquence, 3 de canaux, 5 de profondeur, 36 de longueur (inconnue).
    let packed = u64::from(format.sample_rate) << 44
        | (format.channels as u64 - 1) << 41
        | u64::from(FULL_BITS - 1) << 36;
    block.extend(packed.to_be_bytes());
    // Empreinte absente.
    block.extend([0; 16]);
    block.into_boxed_slice()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Accord qui remplit toute la plage, posé exactement sur `bits` bits.
    fn music(format: LiveFormat, bits: u32, block: usize) -> Vec<f32> {
        let max = (1u32 << (bits - 1)) as f32;
        let frames = format.block_frames();
        (0..frames)
            .flat_map(|i| {
                let t = (block * frames + i) as f32 / format.sample_rate as f32;
                let left = (t * 440.0 * 6.283).sin() * 0.6 + (t * 1_318.5 * 6.283).sin() * 0.39;
                let right = (t * 660.0 * 6.283).sin() * 0.9;
                [left, right].into_iter().take(format.channels)
            })
            .map(|s| (s * max).round() / max)
            .collect()
    }

    #[test]
    fn a_live_block_arrives_bit_exact() {
        for sample_rate in [44_100, 48_000, 96_000] {
            for channels in [1, 2] {
                for bits in [FULL_BITS, LIGHT_BITS] {
                    let format = LiveFormat { sample_rate, channels };
                    let mut encoder = LiveEncoder::new(format, bits).expect("codeur");
                    let mut decoder = LiveDecoder::new(format).expect("décodeur");
                    for block in 0..20 {
                        let sent = music(format, bits, block);
                        let coded = encoder.encode(&sent).expect("codage");
                        assert_eq!(decoder.decode(coded).expect("décodage"), sent, "{format:?} {bits}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_16_bit_source_is_not_sent_as_24_bits() {
        let format = LiveFormat { sample_rate: 48_000, channels: 2 };
        let coded = |source_bits, bits| {
            let mut encoder = LiveEncoder::new(format, bits).expect("codeur");
            encoder.encode(&music(format, source_bits, 3)).expect("codage")
        };
        assert_eq!(coded(LIGHT_BITS, FULL_BITS), coded(LIGHT_BITS, LIGHT_BITS));
        assert!(coded(FULL_BITS, FULL_BITS).len() > coded(FULL_BITS, LIGHT_BITS).len());
    }

    #[test]
    fn extreme_and_invalid_samples_do_not_break_a_block() {
        let format = LiveFormat { sample_rate: 48_000, channels: 1 };
        let mut encoder = LiveEncoder::new(format, FULL_BITS).expect("codeur");
        let mut decoder = LiveDecoder::new(format).expect("décodeur");
        let mut block = vec![0.0; format.block_frames()];
        block[..5].copy_from_slice(&[f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 4.0, -4.0]);
        let heard = decoder.decode(encoder.encode(&block).expect("codage")).expect("décodage");
        assert_eq!(heard[0], 0.0);
        assert!(heard[1] > 0.99 && heard[2] == -1.0 && heard[3] > 0.99 && heard[4] == -1.0);
    }

    #[test]
    fn foreign_data_is_refused_without_panic() {
        let format = LiveFormat { sample_rate: 48_000, channels: 2 };
        let mut decoder = LiveDecoder::new(format).expect("décodeur");
        assert!(decoder.decode(Vec::new()).is_err());
        assert!(decoder.decode(vec![0xFF; 5_000]).is_err());
        let mono = LiveFormat { channels: 1, ..format };
        let coded = LiveEncoder::new(mono, FULL_BITS)
            .and_then(|mut e| e.encode(&vec![0.1; mono.block_frames()]))
            .expect("codage");
        assert!(decoder.decode(coded.clone()).is_err());
        let stereo = LiveEncoder::new(format, FULL_BITS)
            .and_then(|mut e| e.encode(&vec![0.1; 2 * format.block_frames()]))
            .expect("codage");
        assert!(LiveDecoder::new(mono).expect("décodeur").decode(stereo).is_err());
        // Bloc abîmé à chaque octet possible : une erreur ou du son, jamais un arrêt.
        for i in 0..coded.len() {
            let mut broken = coded.clone();
            broken[i] ^= 0x5A;
            let _ = LiveDecoder::new(mono).expect("décodeur").decode(broken);
        }
        assert!(!LiveFormat { sample_rate: 0, channels: 2 }.is_supported());
        assert!(!LiveFormat { sample_rate: 48_000, channels: 9 }.is_supported());
    }
}
