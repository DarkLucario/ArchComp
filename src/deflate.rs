//! Reusable raw Deflate encoder for fixed-size blocks.

use std::io;

use flate2::{Compress, Compression, FlushCompress, Status};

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
