//! LZMA settings shared by the CHD, RVZ and 7z encoders.

use std::io::{self, Write};

use lzma_rust2::{Lzma2Options, Lzma2Writer, LzmaOptions, LzmaWriter};

/// Longer matches and deeper searches take much more time and save almost nothing.
const NICE_LENGTH: u32 = 64;
const SEARCH_DEPTH: i32 = 32;

/// How many high bits of the previous byte, and low bits of the position, predict a literal.
pub(crate) type Model = [u32; 2];

fn lzma_options(dictionary: u32) -> LzmaOptions {
    let mut options = LzmaOptions::with_preset(9);
    options.dict_size = dictionary;
    options.nice_len = NICE_LENGTH;
    options.depth_limit = SEARCH_DEPTH;
    options
}

fn lzma2_options(dictionary: u32, model: Model) -> Lzma2Options {
    let mut options = Lzma2Options::with_preset(9);
    options.lzma_options = lzma_options(dictionary);
    [options.lzma_options.lc, options.lzma_options.lp] = model;
    options
}

/// The dictionary must be a power of two of at least 4096 bytes.
pub(crate) fn lzma2_writer<W: Write>(output: W, dictionary: u32, model: Model) -> Lzma2Writer<W> {
    Lzma2Writer::new(output, lzma2_options(dictionary, model))
}

/// Encodes a dictionary size as an LZMA2 property. The size must be a power of two.
pub(crate) fn lzma2_dictionary_property(dictionary: u32) -> u8 {
    debug_assert!(dictionary.is_power_of_two() && dictionary >= 4096);
    (dictionary.ilog2() as u8 - 12) * 2
}

/// Compresses a whole buffer to LZMA2.
pub(crate) fn lzma2(bytes: &[u8], maximum_dictionary: usize, model: Model) -> io::Result<Vec<u8>> {
    let dictionary = bytes.len().clamp(4096, maximum_dictionary).next_power_of_two() as u32;
    let mut encoder = lzma2_writer(Vec::new(), dictionary, model);
    encoder.write_all(bytes)?;
    encoder.finish()
}

/// Compresses blocks to raw LZMA1 with default models and no header or end marker.
#[derive(Clone)]
pub(crate) struct RawLzma(LzmaOptions);

impl RawLzma {
    pub(crate) fn new(block_size: usize) -> Self {
        Self(lzma_options(block_size.next_power_of_two() as u32))
    }

    pub(crate) fn encode(&self, block: &[u8]) -> io::Result<Vec<u8>> {
        let mut encoder = LzmaWriter::new_no_header(Vec::new(), &self.0, false)?;
        encoder.write_all(block)?;
        encoder.finish()
    }
}
