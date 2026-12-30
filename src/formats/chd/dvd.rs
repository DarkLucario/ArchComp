//! DVD images: ISO files as 2048-byte units.

use std::io::{self, Read, Seek, SeekFrom, Write};

use super::{encode, Compress, Layout};
use crate::{invalid, lzma::RawLzma, progress::Progress};

const UNIT: usize = 2048;
/// Larger hunks compress better, and cost more memory and time per random read.
const HUNK: usize = 512 * 1024;
const MAXIMUM_SIZE: u64 = 16 * 1024 * 1024 * 1024;

/// Position in the layout's codec list.
const LZMA: u8 = 0;

pub fn encode_dvd(
    mut input: impl Read + Seek,
    output: &mut (impl Write + Seek),
    progress: &mut Progress<'_>,
) -> io::Result<()> {
    let size = input.seek(SeekFrom::End(0))?;
    if size == 0 || size % UNIT as u64 != 0 || size > MAXIMUM_SIZE {
        return Err(invalid(
            "DVD CHD expects a nonempty ISO of whole 2048-byte sectors up to 16 GiB.",
        ));
    }
    input.rewind()?;
    let layout = Layout {
        logical: size,
        unit: UNIT,
        hunk_size: HUNK,
        codecs: &[b"lzma"],
        metadata: &[(*b"DVD ", vec![0])],
    };
    let mut remaining = size;
    encode(
        layout,
        output,
        progress,
        || RawLzma::new(HUNK),
        |hunk| {
            let count = remaining.min(hunk.len() as u64) as usize;
            input.read_exact(&mut hunk[..count])?;
            remaining -= count as u64;
            Ok(())
        },
    )
}

impl Compress for RawLzma {
    fn compress(&mut self, hunk: &[u8]) -> io::Result<(u8, Vec<u8>)> {
        Ok((LZMA, self.encode(hunk)?))
    }
}
