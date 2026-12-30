//! ZIP archives with near-optimal Deflate, compressed as independent segments in parallel.

use std::{
    fs::File,
    io::{self, BufReader, Read, Seek, Write},
    path::Path,
    sync::Arc,
};

use flate2::Crc;
use zip::ZipArchive;

use crate::{
    deflate::{
        bits::BitWriter,
        optimal::{join, Effort, Encoder, Piece, WINDOW},
    },
    invalid,
    progress::Progress,
    workers,
};

mod container;

use container::{Entry, Method, Writer};

const EFFORT: Effort = Effort { chain: 1024, passes: 15 };
const SEGMENT: usize = 512 * 1024;
const BATCH_SEGMENTS: usize = workers::LIMIT * 4;

pub fn is_zip(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("zip"))
}

/// Writes one file, or every entry of an existing ZIP. Returns the size of the archive.
pub fn encode(
    input: &Path,
    output: &mut (impl Write + Seek),
    progress: &mut Progress<'_>,
) -> io::Result<u64> {
    let mut archive = Archive::new(output, progress);
    let source = BufReader::with_capacity(128 * 1024, File::open(input)?);
    if is_zip(input) {
        archive.copy_entries(ZipArchive::new(source).map_err(io::Error::other)?)?;
    } else {
        let size = source.get_ref().metadata()?.len();
        let name = input.file_name().and_then(|name| name.to_str());
        let name = name.ok_or_else(|| invalid("Filename is not UTF-8."))?.to_owned();
        archive.progress.begin(size);
        archive.add(Entry { name, size }, source)?;
    }
    archive.finish()
}

struct Segment {
    /// Set on the first segment of an entry.
    entry: Option<Entry>,
    /// Up to one window of history, then the segment.
    data: Arc<Vec<u8>>,
    start: usize,
    /// Checksum of the whole entry, set on its last segment.
    crc: Option<u32>,
}

struct Archive<'a, 'p, W> {
    writer: Writer<W>,
    progress: &'a mut Progress<'p>,
    /// Segments of one or more entries that are waiting for a full batch.
    waiting: Vec<Segment>,
    bits: BitWriter,
    compressed: u64,
}

impl<'a, 'p, W: Write + Seek> Archive<'a, 'p, W> {
    fn new(output: W, progress: &'a mut Progress<'p>) -> Self {
        let (writer, bits) = (Writer::new(output), BitWriter::default());
        Self { writer, progress, waiting: Vec::new(), bits, compressed: 0 }
    }

    fn copy_entries(&mut self, mut source: ZipArchive<impl Read + Seek>) -> io::Result<()> {
        let mut total = 0u64;
        for index in 0..source.len() {
            let entry = source.by_index_raw(index).map_err(io::Error::other)?;
            total = total.checked_add(entry.size()).ok_or_else(|| invalid("ZIP is too large."))?;
        }
        self.progress.begin(total);
        for index in 0..source.len() {
            let entry = source.by_index(index).map_err(io::Error::other)?;
            if entry.encrypted() || entry.is_symlink() || entry.enclosed_name().is_none() {
                return Err(invalid("This ZIP contains an encrypted or unsupported entry."));
            }
            let name = std::str::from_utf8(entry.name_raw())
                .map_err(|_| invalid("ZIP entry name is not UTF-8."))?
                .to_owned();
            let size = if entry.is_dir() { 0 } else { entry.size() };
            self.add(Entry { name, size }, entry)?;
        }
        Ok(())
    }

    fn add(&mut self, entry: Entry, mut source: impl Read) -> io::Result<()> {
        let mut remaining = entry.size;
        let mut entry = Some(entry);
        let mut crc = Crc::new();
        let mut history = Vec::new();
        loop {
            let size = remaining.min(SEGMENT as u64);
            let start = history.len();
            let mut data = history;
            data.reserve_exact(size as usize);
            source.by_ref().take(size).read_to_end(&mut data)?;
            if data.len() - start != size as usize {
                return Err(invalid("The input is shorter than its declared size."));
            }
            crc.update(&data[start..]);
            remaining -= size;
            let last = remaining == 0;
            if last && source.read(&mut [0])? != 0 {
                return Err(invalid("The input is longer than its declared size."));
            }
            history = data[data.len().saturating_sub(WINDOW)..].to_vec();
            let crc = last.then(|| crc.sum());
            self.waiting.push(Segment { entry: entry.take(), data: Arc::new(data), start, crc });
            if self.waiting.len() == BATCH_SEGMENTS {
                self.flush()?;
            }
            if last {
                return Ok(());
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        let segments = std::mem::take(&mut self.waiting);
        workers::ordered(
            segments,
            || Encoder::new(EFFORT),
            |encoder, segment| {
                let pieces =
                    encoder.encode_segment(&segment.data, segment.start, segment.crc.is_some());
                Ok((segment, pieces))
            },
            |(segment, pieces)| self.write(segment, &pieces),
        )
    }

    fn write(&mut self, mut segment: Segment, pieces: &[Piece]) -> io::Result<()> {
        let whole = segment.entry.is_some() && segment.crc.is_some();
        if let Some(entry) = segment.entry.take() {
            self.writer.start_entry(entry)?;
            self.compressed = 0;
        }
        join(&mut self.bits, pieces);
        if segment.crc.is_some() {
            self.bits.align();
        }
        let mut bytes = self.bits.take();
        let mut method = Method::Deflated;
        let raw = &segment.data[segment.start..];
        if whole && bytes.len() >= raw.len() {
            method = Method::Stored;
            bytes = raw.to_vec();
        }
        self.writer.data().write_all(&bytes)?;
        self.compressed += bytes.len() as u64;
        if let Some(crc) = segment.crc {
            self.writer.finish_entry(method, crc, self.compressed)?;
        }
        self.progress.advance(raw.len());
        Ok(())
    }

    fn finish(mut self) -> io::Result<u64> {
        self.flush()?;
        self.writer.finish()
    }
}
