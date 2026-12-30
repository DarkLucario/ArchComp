//! FLAC frames for CD audio, with the smallest of several predictor settings for each frame.

use std::io;

use flacenc::{
    bitsink::ByteSink,
    component::{BitRepr, Frame, StreamInfo},
    config, encode_fixed_size_frame,
    error::{Verified, Verify},
    source::{Fill, FrameBuf},
};

const CHANNELS: usize = 2;
const SAMPLE_RATE: usize = 44100;
const SAMPLE_BITS: usize = 16;
/// Samples per channel in one FLAC frame, which CHD readers derive from the hunk size.
const BLOCK: usize = 2352;

// Every combination of these is tried. Coarse coefficients take less space, and fine ones predict
// better.
const ORDERS: [usize; 3] = [6, 9, 12];
const PRECISIONS: [usize; 2] = [10, 13];

pub(super) struct FlacEncoder {
    configs: Vec<Verified<config::Encoder>>,
    stream: StreamInfo,
}

fn failed(error: impl std::fmt::Display) -> io::Error {
    io::Error::other(format!("FLAC encoding failed: {error}"))
}

impl FlacEncoder {
    pub(super) fn new() -> Self {
        let mut configs = Vec::new();
        for order in ORDERS {
            for precision in PRECISIONS {
                let mut config = config::Encoder::default();
                config.block_size = BLOCK;
                config.subframe_coding.qlpc.lpc_order = order;
                config.subframe_coding.qlpc.quant_precision = precision;
                configs.push(config.into_verified().expect("the settings are valid"));
            }
        }
        let stream =
            StreamInfo::new(SAMPLE_RATE, CHANNELS, SAMPLE_BITS).expect("the CD format is valid");
        Self { configs, stream }
    }

    /// Encodes big-endian 16-bit stereo to frames without a stream header.
    pub(super) fn encode(&self, data: &[u8]) -> io::Result<Vec<u8>> {
        let (samples, _) = data.as_chunks::<2>();
        let samples: Vec<i32> =
            samples.iter().map(|bytes| i32::from(i16::from_be_bytes(*bytes))).collect();
        let mut sink = ByteSink::new();
        for (number, block) in samples.chunks(BLOCK * CHANNELS).enumerate() {
            let mut buffer = FrameBuf::with_size(CHANNELS, BLOCK).map_err(failed)?;
            buffer.fill_interleaved(block).map_err(failed)?;
            let mut best: Option<Frame> = None;
            for config in &self.configs {
                let frame = encode_fixed_size_frame(config, &buffer, number, &self.stream)
                    .map_err(failed)?;
                if best.as_ref().is_none_or(|best| frame.count_bits() < best.count_bits()) {
                    best = Some(frame);
                }
            }
            best.expect("there is a setting").write(&mut sink).map_err(failed)?;
        }
        Ok(sink.into_inner())
    }
}
