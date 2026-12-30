//! ZIP headers, with ZIP64 fields only where a value needs them.

use std::io::{self, Seek, SeekFrom, Write};

use crate::invalid;

const LOCAL: u32 = 0x0403_4b50;
const CENTRAL: u32 = 0x0201_4b50;
const END: u32 = 0x0605_4b50;
const END_64: u32 = 0x0606_4b50;
const LOCATOR_64: u32 = 0x0706_4b50;
const UTF_8: u16 = 1 << 11;
const DIRECTORY: u32 = 0x10;
/// 1980-01-01, the earliest ZIP date. A fixed date keeps the output reproducible.
const DATE: u16 = 1 << 5 | 1;
const LIMIT: u64 = u32::MAX as u64;
/// Smaller than `LIMIT`, because the compressed size of incompressible data is a little larger.
const LARGE: u64 = 0xff00_0000;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub(super) enum Method {
    Stored = 0,
    Deflated = 8,
}

pub(super) struct Entry {
    pub(super) name: String,
    pub(super) size: u64,
}

struct Written {
    entry: Entry,
    method: Method,
    crc: u32,
    compressed: u64,
    offset: u64,
}

pub(super) struct Writer<W> {
    output: W,
    entries: Vec<Written>,
}

fn u32s(values: &[u32]) -> impl Iterator<Item = u8> + '_ {
    values.iter().flat_map(|value| value.to_le_bytes())
}

fn u16s(values: &[u16]) -> impl Iterator<Item = u8> + '_ {
    values.iter().flat_map(|value| value.to_le_bytes())
}

/// The fields that local and central headers share, from the flags to the uncompressed size.
fn common(written: &Written, large: bool) -> Vec<u8> {
    let size = |size: u64| if large { u32::MAX } else { size as u32 };
    let flags = if written.entry.name.is_ascii() { 0 } else { UTF_8 };
    let mut bytes: Vec<u8> = u16s(&[flags, written.method as u16, 0, DATE]).collect();
    bytes.extend(u32s(&[written.crc, size(written.compressed), size(written.entry.size)]));
    bytes
}

fn version(large: bool) -> u16 {
    if large {
        45
    } else {
        20
    }
}

impl<W: Write + Seek> Writer<W> {
    pub(super) fn new(output: W) -> Self {
        Self { output, entries: Vec::new() }
    }

    /// Reserves the header of an entry. Its data goes to [`Self::data`], then [`Self::finish_entry`].
    pub(super) fn start_entry(&mut self, entry: Entry) -> io::Result<()> {
        if entry.name.len() > usize::from(u16::MAX) {
            return Err(invalid("ZIP entry name is too long."));
        }
        let offset = self.output.stream_position()?;
        let method = Method::Stored;
        self.entries.push(Written { entry, method, crc: 0, compressed: 0, offset });
        self.write_local_header()
    }

    pub(super) fn data(&mut self) -> &mut W {
        &mut self.output
    }

    pub(super) fn finish_entry(
        &mut self,
        method: Method,
        crc: u32,
        compressed: u64,
    ) -> io::Result<()> {
        let written = self.entries.last_mut().expect("an entry was started");
        (written.method, written.crc, written.compressed) = (method, crc, compressed);
        let offset = written.offset;
        let end = self.output.stream_position()?;
        self.output.seek(SeekFrom::Start(offset))?;
        self.write_local_header()?;
        self.output.seek(SeekFrom::Start(end))?;
        Ok(())
    }

    fn write_local_header(&mut self) -> io::Result<()> {
        let written = self.entries.last().expect("an entry was started");
        let large = written.entry.size >= LARGE;
        let mut header: Vec<u8> = u32s(&[LOCAL]).chain(u16s(&[version(large)])).collect();
        header.extend(common(written, large));
        header.extend(u16s(&[written.entry.name.len() as u16, if large { 20 } else { 0 }]));
        header.extend(written.entry.name.as_bytes());
        if large {
            header.extend(u16s(&[1, 16]));
            header.extend(written.entry.size.to_le_bytes());
            header.extend(written.compressed.to_le_bytes());
        }
        self.output.write_all(&header)
    }

    /// Writes the central directory and returns the size of the archive.
    pub(super) fn finish(mut self) -> io::Result<u64> {
        let start = self.output.stream_position()?;
        for written in &self.entries {
            let large = written.entry.size >= LARGE;
            let far = written.offset >= LIMIT;
            let mut extra = Vec::new();
            if large {
                extra.extend(written.entry.size.to_le_bytes());
                extra.extend(written.compressed.to_le_bytes());
            }
            if far {
                extra.extend(written.offset.to_le_bytes());
            }
            if !extra.is_empty() {
                let size = extra.len() as u16;
                extra.splice(0..0, u16s(&[1, size]));
            }
            let name = &written.entry.name;
            let needed = version(large || far);
            let mut header: Vec<u8> = u32s(&[CENTRAL]).chain(u16s(&[needed, needed])).collect();
            header.extend(common(written, large));
            header.extend(u16s(&[name.len() as u16, extra.len() as u16, 0, 0, 0]));
            let attributes = if name.ends_with('/') { DIRECTORY } else { 0 };
            header.extend(u32s(&[attributes, written.offset.min(LIMIT) as u32]));
            header.extend(name.as_bytes());
            header.extend(extra);
            self.output.write_all(&header)?;
        }
        let end = self.output.stream_position()?;
        let (count, size) = (self.entries.len() as u64, end - start);
        let mut footer = Vec::new();
        if count >= u64::from(u16::MAX) || start >= LIMIT || size >= LIMIT {
            footer.extend(u32s(&[END_64]));
            footer.extend(44u64.to_le_bytes());
            footer.extend(u16s(&[45, 45]));
            footer.extend(u32s(&[0, 0]));
            footer.extend([count, count, size, start].iter().flat_map(|value| value.to_le_bytes()));
            footer.extend(u32s(&[LOCATOR_64, 0]));
            footer.extend(end.to_le_bytes());
            footer.extend(u32s(&[1]));
        }
        let short_count = count.min(u64::from(u16::MAX)) as u16;
        footer.extend(u32s(&[END]));
        footer.extend(u16s(&[0, 0, short_count, short_count]));
        footer.extend(u32s(&[size.min(LIMIT) as u32, start.min(LIMIT) as u32]));
        footer.extend(u16s(&[0]));
        self.output.write_all(&footer)?;
        self.output.stream_position()
    }
}
