//! Raw Deflate encoders: a fast one for fixed-size blocks, and a near-optimal one.

use std::io;

use flate2::{Compress, Compression, FlushCompress, Status};

pub(crate) mod bits;
mod huffman;
pub(crate) mod optimal;
mod split;
mod tokens;

#[cfg(test)]
mod tests;

pub(crate) struct Deflater {
    encoder: Compress,
    output: Vec<u8>,
}

impl Deflater {
    pub(crate) fn new(level: u32, maximum_input: usize) -> Self {
        Self {
            encoder: Compress::new(Compression::new(level), false),
            output: Vec::with_capacity(maximum_input + maximum_input / 1000 + 256),
        }
    }

    pub(crate) fn encode(&mut self, bytes: &[u8]) -> io::Result<&[u8]> {
        self.encoder.reset();
        self.output.clear();
        let status = self.encoder.compress_vec(bytes, &mut self.output, FlushCompress::Finish)?;
        if status != Status::StreamEnd {
            return Err(io::Error::other("Deflate exceeded the block output buffer."));
        }
        Ok(&self.output)
    }
}
