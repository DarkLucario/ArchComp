//! Solid 7z archives with one LZMA2 stream.

use std::{
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

use flate2::Crc;

use crate::{
    invalid,
    lzma::{lzma2, lzma2_dictionary_property, lzma2_writer, Model},
    progress::Progress,
};

const MAXIMUM_FILES: usize = 128;
const MAXIMUM_DICTIONARY: u64 = 32 << 20;
const SIGNATURE_HEADER: u64 = 32;

// Property identifiers from the 7z format description.
const END: u8 = 0x00;
const HEADER: u8 = 0x01;
const MAIN_STREAMS: u8 = 0x04;
const FILES: u8 = 0x05;
const PACK_INFO: u8 = 0x06;
const UNPACK_INFO: u8 = 0x07;
const SUBSTREAMS: u8 = 0x08;
const SIZE: u8 = 0x09;
const CRC: u8 = 0x0a;
const FOLDER: u8 = 0x0b;
const CODER_SIZES: u8 = 0x0c;
const STREAM_COUNT: u8 = 0x0d;
const EMPTY_STREAM: u8 = 0x0e;
const EMPTY_FILE: u8 = 0x0f;
const NAMES: u8 = 0x11;
const ENCODED_HEADER: u8 = 0x17;

struct FileEntry {
    name: String,
    size: u64,
    crc: u32,
}

/// Rejects an output inside the input folder, where the archive would include itself.
pub fn check_output_folder(input: &Path, output: &Path) -> io::Result<()> {
    let folder = output.parent().filter(|folder| !folder.as_os_str().is_empty());
    if input.is_dir() && input.canonicalize()? == folder.unwrap_or(Path::new(".")).canonicalize()? {
        return Err(invalid("Choose an output outside the input folder."));
    }
    Ok(())
}

fn input_files(input: &Path) -> io::Result<Vec<PathBuf>> {
    if !input.is_dir() {
        return Ok(vec![input.to_owned()]);
    }
    let mut paths = Vec::new();
    for entry in fs::read_dir(input)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            return Err(invalid("7z input must contain only regular files."));
        }
        paths.push(entry.path());
    }
    if paths.is_empty() || paths.len() > MAXIMUM_FILES {
        return Err(invalid("Choose between 1 and 128 files for solid 7z."));
    }
    // Revisions of one game usually sort together, which keeps their matches close.
    paths.sort();
    Ok(paths)
}

/// Writes a file, or the regular files directly inside a folder.
pub fn encode(
    input: &Path,
    output: &mut (impl Write + Seek),
    model: Model,
    progress: &mut Progress<'_>,
) -> io::Result<()> {
    let mut files = Vec::new();
    for path in input_files(input)? {
        let name = path.file_name().and_then(|name| name.to_str());
        let name = name.ok_or_else(|| invalid("Filename is not UTF-8."))?.to_owned();
        let source = File::open(&path)?;
        let size = source.metadata()?.len();
        files.push((source, FileEntry { name, size, crc: 0 }));
    }
    let total: u64 = files.iter().map(|(_, entry)| entry.size).sum();
    let dictionary = total.clamp(4096, MAXIMUM_DICTIONARY).next_power_of_two() as u32;
    progress.begin(total);

    output.write_all(&[0; SIGNATURE_HEADER as usize])?;
    let mut entries = Vec::with_capacity(files.len());
    if total > 0 {
        let mut encoder = lzma2_writer(&mut *output, dictionary, model);
        for (mut source, mut entry) in files {
            entry.crc = copy(&mut source, &mut encoder, entry.size, progress)?;
            entries.push(entry);
        }
        encoder.finish()?;
    } else {
        entries.extend(files.into_iter().map(|(_, entry)| entry));
    }
    let packed = output.stream_position()? - SIGNATURE_HEADER;

    let mut header = header(&entries, dictionary, packed, total);
    let mut header_offset = packed;
    let small = lzma2(&header, 4096, [3, 0])?;
    let mut wrapper = vec![ENCODED_HEADER];
    let stream = Stream { offset: packed, packed: small.len() as u64, dictionary: 4096 };
    stream.describe(&mut wrapper, header.len() as u64, Some(checksum(&header)));
    wrapper.push(END);
    if small.len() + wrapper.len() < header.len() {
        output.write_all(&small)?;
        header_offset += small.len() as u64;
        header = wrapper;
    }
    output.write_all(&header)?;

    let mut start = Vec::with_capacity(20);
    start.extend(header_offset.to_le_bytes());
    start.extend((header.len() as u64).to_le_bytes());
    start.extend(checksum(&header).to_le_bytes());
    output.seek(SeekFrom::Start(0))?;
    output.write_all(b"7z\xbc\xaf\x27\x1c\x00\x04")?;
    output.write_all(&checksum(&start).to_le_bytes())?;
    output.write_all(&start)
}

fn copy(
    source: &mut File,
    output: &mut impl Write,
    size: u64,
    progress: &mut Progress<'_>,
) -> io::Result<u32> {
    let mut buffer = vec![0; 128 * 1024];
    let mut crc = Crc::new();
    let mut copied = 0;
    loop {
        let count = source.read(&mut buffer)?;
        copied += count as u64;
        if count == 0 && copied == size {
            return Ok(crc.sum());
        }
        if count == 0 || copied > size {
            return Err(invalid("An input file changed during compression."));
        }
        crc.update(&buffer[..count]);
        output.write_all(&buffer[..count])?;
        progress.advance(count);
    }
}

fn checksum(bytes: &[u8]) -> u32 {
    let mut crc = Crc::new();
    crc.update(bytes);
    crc.sum()
}

/// Appends a 7z number: leading one bits of the first byte count the bytes that follow it.
fn number(output: &mut Vec<u8>, value: u64) {
    let extra = (0..8).find(|&extra| value < 1 << (7 * (extra + 1))).unwrap_or(8);
    let mask = !(0xffu16 >> extra) as u8;
    let high = if extra < 8 { (value >> (8 * extra)) as u8 } else { 0 };
    output.push(mask | high);
    output.extend_from_slice(&value.to_le_bytes()[..extra]);
}

fn bit_field(flags: impl Iterator<Item = bool>) -> Vec<u8> {
    let flags: Vec<bool> = flags.collect();
    let byte = |chunk: &[bool]| {
        chunk.iter().enumerate().fold(0, |byte, (i, &flag)| byte | u8::from(flag) << (7 - i))
    };
    flags.chunks(8).map(byte).collect()
}

struct Stream {
    offset: u64,
    packed: u64,
    dictionary: u32,
}

impl Stream {
    /// Describes one LZMA2 stream that decodes to `size` bytes.
    fn describe(&self, output: &mut Vec<u8>, size: u64, crc: Option<u32>) {
        output.push(PACK_INFO);
        number(output, self.offset);
        number(output, 1);
        output.push(SIZE);
        number(output, self.packed);
        output.push(END);
        // One folder with one coder: a one-byte identifier (0x21, LZMA2) and one property byte.
        let property = lzma2_dictionary_property(self.dictionary);
        output.extend([UNPACK_INFO, FOLDER, 1, 0, 1, 0x21, 0x21, 1, property, CODER_SIZES]);
        number(output, size);
        if let Some(crc) = crc {
            output.extend([CRC, 1]);
            output.extend(crc.to_le_bytes());
        }
        output.push(END);
    }
}

fn header(entries: &[FileEntry], dictionary: u32, packed: u64, total: u64) -> Vec<u8> {
    let mut header = vec![HEADER];
    let stored: Vec<_> = entries.iter().filter(|entry| entry.size > 0).collect();
    if !stored.is_empty() {
        header.push(MAIN_STREAMS);
        Stream { offset: 0, packed, dictionary }.describe(&mut header, total, None);
        header.push(SUBSTREAMS);
        if stored.len() > 1 {
            header.push(STREAM_COUNT);
            number(&mut header, stored.len() as u64);
            header.push(SIZE);
            // The last size follows from the total.
            for entry in &stored[..stored.len() - 1] {
                number(&mut header, entry.size);
            }
        }
        header.extend([CRC, 1]);
        header.extend(stored.iter().flat_map(|entry| entry.crc.to_le_bytes()));
        header.extend([END, END]);
    }

    let property = |header: &mut Vec<u8>, kind: u8, bytes: &[u8]| {
        header.push(kind);
        number(header, bytes.len() as u64);
        header.extend_from_slice(bytes);
    };
    header.push(FILES);
    number(&mut header, entries.len() as u64);
    let empty = entries.len() - stored.len();
    if empty > 0 {
        let flags = bit_field(entries.iter().map(|entry| entry.size == 0));
        property(&mut header, EMPTY_STREAM, &flags);
        // An empty stream is a folder unless it is also marked as an empty file.
        property(&mut header, EMPTY_FILE, &bit_field((0..empty).map(|_| true)));
    }
    let mut names = vec![0];
    for entry in entries {
        let units = entry.name.encode_utf16().chain([0]);
        names.extend(units.flat_map(|unit| unit.to_le_bytes()));
    }
    property(&mut header, NAMES, &names);
    header.extend([END, END]);
    header
}
