use std::{
    collections::hash_map::DefaultHasher,
    fs::{self, File},
    hash::{Hash, Hasher},
    io::{self, BufReader, Read, Seek, SeekFrom, Write},
    path::Path,
};

use lzma_rust2::{LzmaOptions, LzmaWriter};
use sha1::{Digest, Sha1};

use super::{invalid, workers, Deflater, PassProgress};
use std::sync::Arc;

const HEADER: u64 = 124;
const CD_UNIT: usize = 2448;
const DVD_UNIT: usize = 2048;
const CD_HUNK: usize = CD_UNIT * 8;
const DEFLATE: u8 = 0;
const LZMA: u8 = 1;
const CD_DEFLATE: u8 = 2;
const CD_LZMA: u8 = 3;
const STORED: u8 = 4;
const SELF_REFERENCE: u8 = 5;
const RECENT_HUNKS: usize = 32;

struct Track {
    file: String,
    mode: &'static str,
    sector: usize,
    index: Option<u64>,
}

fn timestamp(value: &str) -> Option<u64> {
    let mut items = value.split(':');
    let minutes: u64 = items.next()?.parse().ok()?;
    let seconds: u64 = items.next()?.parse().ok()?;
    let frames: u64 = items.next()?.parse().ok()?;
    if items.next().is_some() || seconds >= 60 || frames >= 75 {
        return None;
    }
    minutes.checked_mul(4500)?.checked_add(seconds * 75 + frames)
}

fn parse_cue(path: &Path) -> io::Result<Vec<Track>> {
    if fs::metadata(path)?.len() > 256 * 1024 {
        return Err(invalid("CUE file exceeds 256 KiB."));
    }
    let text = fs::read_to_string(path)?;
    let mut tracks: Vec<Track> = Vec::new();
    let mut file = "";
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.trim();
        let mut words = line.split_ascii_whitespace();
        match words.next().unwrap_or("").to_ascii_uppercase().as_str() {
            "FILE" => {
                let value = line[4..].trim();
                let (name, kind) = if let Some(quoted) = value.strip_prefix('"') {
                    quoted.split_once('"').ok_or_else(|| invalid("Unclosed CUE filename."))?
                } else {
                    value.split_once(char::is_whitespace).ok_or_else(|| invalid("Invalid CUE FILE."))?
                };
                if name.is_empty()
                    || name == "." || name == ".."
                    || name.contains(['/', '\\', ':', '\0', '\n', '\r'])
                    || !kind.trim().eq_ignore_ascii_case("BINARY")
                {
                    return Err(invalid("CUE needs local BINARY tracks in the same folder."));
                }
                file = name;
            }
            "TRACK" => {
                let number = words.next().and_then(|word| word.parse::<usize>().ok());
                if file.is_empty() || number != Some(tracks.len() + 1) || tracks.len() >= 99 {
                    return Err(invalid("CUE track numbers must start at 01 and follow in order."));
                }
                let (mode, sector) = match words.next().unwrap_or("").to_ascii_uppercase().as_str() {
                    "MODE1/2048" => ("MODE1", 2048),
                    "MODE1/2352" => ("MODE1_RAW", 2352),
                    "MODE2/2336" => ("MODE2", 2336),
                    "MODE2/2352" => ("MODE2_RAW", 2352),
                    "AUDIO" => ("AUDIO", 2352),
                    _ => return Err(invalid("Unsupported CUE track mode.")),
                };
                tracks.push(Track { file: file.to_owned(), mode, sector, index: None });
            }
            "INDEX" => {
                let track = tracks.last_mut().ok_or_else(|| invalid("INDEX without TRACK."))?;
                let index = words.next();
                let frames = words.next().and_then(timestamp);
                if index != Some("01") || frames.is_none() || track.index.is_some() {
                    return Err(invalid("This build supports INDEX 01 only. Tracks with additional indexes need chdman."));
                }
                track.index = frames;
            }
            "" | "REM" | "TITLE" | "PERFORMER" | "SONGWRITER" | "CATALOG" | "ISRC" => {}
            _ => return Err(invalid(format!("Unsupported CUE directive: {line}"))),
        }
    }
    if tracks.is_empty() || tracks.iter().any(|track| track.index.is_none()) {
        return Err(invalid("Every CUE track must have an INDEX 01."));
    }
    Ok(tracks)
}

pub fn cue_files(path: &Path) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    for track in parse_cue(path)? {
        if !names.contains(&track.file) {
            names.push(track.file);
        }
    }
    Ok(names)
}

struct CdTrack {
    input: BufReader<File>,
    audio: bool,
    sector: usize,
    frames: u64,
    padding: u64,
}

pub fn encode_cd(path: &Path, output: &mut (impl Write + Seek), progress: &mut PassProgress<'_>) -> io::Result<()> {
    let tracks = parse_cue(path)?;
    let folder = path.parent().unwrap_or(Path::new("."));
    let mut metadata = Vec::new();
    let mut readers = Vec::new();
    let mut logical = 0u64;
    for (i, track) in tracks.iter().enumerate() {
        let input = File::open(folder.join(&track.file))?;
        let size = input.metadata()?.len();
        if size % track.sector as u64 != 0 {
            return Err(invalid("A CUE track file ends in a partial sector."));
        }
        let start = track.index.unwrap();
        let total = size / track.sector as u64;
        let end = match tracks.get(i + 1).filter(|next| next.file == track.file) {
            Some(next) if next.sector == track.sector => next.index.unwrap(),
            Some(_) => return Err(invalid("Mixed sector sizes in one CUE track file are unsupported.")),
            None => total,
        };
        if i == 0 || tracks[i - 1].file != track.file {
            if start != 0 || tracks[..i].iter().any(|previous| previous.file == track.file) {
                return Err(invalid("Each CUE track file must start at INDEX 01 00:00:00 and be used contiguously."));
            }
        }
        if end <= start || end > total {
            return Err(invalid("CUE indexes fall outside their track file."));
        }
        let frames = end - start;
        let padding = frames.next_multiple_of(4) - frames;
        logical = logical.checked_add((frames + padding) * CD_UNIT as u64)
            .ok_or_else(|| invalid("CD image is too large."))?;
        if logical > 2 * 1024 * 1024 * 1024 {
            return Err(invalid("CD image exceeds 2 GiB."));
        }
        let mut input = BufReader::new(input);
        input.seek(SeekFrom::Start(start * track.sector as u64))?;
        readers.push(CdTrack { input, audio: track.mode == "AUDIO", sector: track.sector, frames, padding });
        let tag = format!("TRACK:{} TYPE:{} SUBTYPE:NONE FRAMES:{} PREGAP:0 PGTYPE:MODE1 PGSUB:NONE POSTGAP:0\0",
            i + 1, track.mode, frames);
        metadata.push((*b"CHT2", tag.into_bytes()));
    }

    let mut readers = readers.iter_mut();
    let mut current = readers.next();
    encode(logical, CD_UNIT, CD_HUNK, true, &metadata, output, progress, |hunk| {
        for frame in hunk.chunks_exact_mut(CD_UNIT) {
            while current.as_ref().is_some_and(|track| track.frames == 0 && track.padding == 0) {
                current = readers.next();
            }
            if let Some(track) = current.as_mut() {
                if track.frames > 0 {
                    let sector = &mut frame[..track.sector];
                    track.input.read_exact(sector)?;
                    if track.audio {
                        for sample in sector.chunks_exact_mut(2) {
                            sample.swap(0, 1);
                        }
                    }
                    track.frames -= 1;
                } else {
                    track.padding -= 1;
                }
            }
        }
        Ok(())
    })
}

pub fn encode_dvd(path: &Path, output: &mut (impl Write + Seek), hunk_size: usize, maximum: bool,
    progress: &mut PassProgress<'_>,
) -> io::Result<()> {
    let file = File::open(path)?;
    let size = file.metadata()?.len();
    if size == 0 || size % DVD_UNIT as u64 != 0 || size > 16 * 1024 * 1024 * 1024 {
        return Err(invalid("DVD CHD expects a nonempty ISO of whole 2048-byte sectors up to 16 GiB."));
    }
    let mut input = BufReader::new(file);
    let mut remaining = size;
    encode(size, DVD_UNIT, hunk_size, maximum, &[(*b"DVD ", vec![0])], output, progress, |hunk| {
        let count = remaining.min(hunk.len() as u64) as usize;
        input.read_exact(&mut hunk[..count])?;
        remaining -= count as u64;
        Ok(())
    })
}

#[derive(Clone, Copy)]
struct Entry {
    kind: u8,
    size: u32,
    crc: u16,
    reference: u32,
}

const fn crc_table() -> [u16; 256] {
    let mut table = [0; 256];
    let mut i = 0;
    while i < 256 {
        let mut value = (i as u16) << 8;
        let mut bit = 0;
        while bit < 8 {
            value = if value & 0x8000 != 0 { (value << 1) ^ 0x1021 } else { value << 1 };
            bit += 1;
        }
        table[i] = value;
        i += 1;
    }
    table
}

fn crc16(start: u16, bytes: &[u8]) -> u16 {
    const TABLE: [u16; 256] = crc_table();
    bytes.iter().fold(start, |crc, byte| (crc << 8) ^ TABLE[usize::from((crc >> 8) as u8 ^ byte)])
}

#[derive(Default)]
struct BitWriter {
    bytes: Vec<u8>,
    used: u8,
}

impl BitWriter {
    fn write(&mut self, value: u32, count: u8) {
        for shift in (0..count).rev() {
            if self.used == 0 {
                self.bytes.push(0);
            }
            *self.bytes.last_mut().unwrap() |= (((value >> shift) & 1) as u8) << (7 - self.used);
            self.used = (self.used + 1) % 8;
        }
    }
}

fn raw_lzma(bytes: &[u8], options: &LzmaOptions) -> io::Result<Vec<u8>> {
    let mut encoder = LzmaWriter::new_no_header(Vec::new(), options, false)?;
    encoder.write_all(bytes)?;
    encoder.finish()
}

fn cd_blocks(hunk: &[u8], deflater: &mut Deflater, options: &LzmaOptions) -> io::Result<(u8, Vec<u8>)> {
    let frames = hunk.len() / CD_UNIT;
    let mut data = Vec::with_capacity(frames * 2352);
    let mut subcode = Vec::with_capacity(frames * 96);
    for frame in hunk.chunks_exact(CD_UNIT) {
        let (sector, subchannel) = frame.split_at(2352);
        data.extend_from_slice(sector);
        subcode.extend_from_slice(subchannel);
    }
    let lzma = raw_lzma(&data, options)?;
    let deflate = deflater.encode(&data)?;
    let (kind, base) = if lzma.len() < deflate.len() { (CD_LZMA, lzma.as_slice()) } else { (CD_DEFLATE, deflate) };
    // CD hunks have eight frames. The zero ECC flag byte keeps every original sector byte.
    let mut encoded = vec![0];
    encoded.extend_from_slice(&(base.len() as u16).to_be_bytes());
    encoded.extend_from_slice(base);
    encoded.extend_from_slice(deflater.encode(&subcode)?);
    Ok((kind, encoded))
}

fn encode(
    logical: u64,
    unit: usize,
    hunk_size: usize,
    maximum: bool,
    metadata: &[([u8; 4], Vec<u8>)],
    output: &mut (impl Write + Seek),
    progress: &mut PassProgress<'_>,
    mut read_hunk: impl FnMut(&mut [u8]) -> io::Result<()>,
) -> io::Result<()> {
    output.seek(SeekFrom::Start(HEADER))?;
    let mut metadata_hashes = Vec::new();
    for (i, (tag, bytes)) in metadata.iter().enumerate() {
        let next = if i + 1 < metadata.len() { output.stream_position()? + 16 + bytes.len() as u64 } else { 0 };
        output.write_all(tag)?;
        output.write_all(&(0x0100_0000 | bytes.len() as u32).to_be_bytes())?;
        output.write_all(&next.to_be_bytes())?;
        output.write_all(bytes)?;
        let mut record = [0; 24];
        record[..4].copy_from_slice(tag);
        record[4..].copy_from_slice(&Sha1::digest(bytes));
        metadata_hashes.push(record);
    }

    let data_start = output.stream_position()?;
    let count = logical.div_ceil(hunk_size as u64);
    let mut entries = Vec::with_capacity(count as usize);
    let mut recent: Vec<Option<(u64, Arc<Vec<u8>>, u32)>> = vec![None; RECENT_HUNKS];
    let mut zero_index = None;
    let mut raw_hash = Sha1::new();
    let mut map_crc = 0xffff;
    let mut offset = data_start;
    progress.begin(logical);
    const HUNKS_PER_BATCH: usize = workers::LIMIT * 8;
    for start in (0..count).step_by(HUNKS_PER_BATCH) {
        progress.check()?;
        let mut hunks = Vec::new();
        for index in start..count.min(start + HUNKS_PER_BATCH as u64) {
            let mut hunk = vec![0; hunk_size];
            read_hunk(&mut hunk)?;
            let length = (logical - index * hunk_size as u64).min(hunk_size as u64) as usize;
            raw_hash.update(&hunk[..length]);
            let is_zero = hunk.iter().all(|&byte| byte == 0);
            let mut hasher = DefaultHasher::new();
            hunk.hash(&mut hasher);
            let hash = hasher.finish();
            let cache_slot = (hash as usize) % RECENT_HUNKS;
            let reference = if is_zero {
                zero_index
            } else {
                recent[cache_slot].as_ref().and_then(|(seen_hash, bytes, prior_index)|
                    (*seen_hash == hash && bytes.as_ref() == &hunk).then_some(*prior_index))
            };
            let source = if let Some(reference) = reference {
                Err(reference)
            } else {
                let hunk = Arc::new(hunk);
                if is_zero {
                    zero_index = Some(index as u32);
                } else {
                    recent[cache_slot] = Some((hash, Arc::clone(&hunk), index as u32));
                }
                Ok(hunk)
            };
            hunks.push((length, source));
        }
        workers::ordered(hunks, move || {
            let mut options = LzmaOptions::with_preset(9);
            options.dict_size = hunk_size.next_power_of_two() as u32;
            options.nice_len = 273;
            (Deflater::new(8, hunk_size), (unit == CD_UNIT).then(|| Deflater::new(9, hunk_size)), options)
        }, { let cancel = std::sync::Arc::clone(&progress.cancel); move |(deflater, cd_deflater, lzma_options): &mut (Deflater, Option<Deflater>, LzmaOptions), (length, source): (usize, Result<Arc<Vec<u8>>, u32>)| {
            if cancel.load(std::sync::atomic::Ordering::Relaxed) { return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled")); }
            let hunk = match source {
                Ok(hunk) => hunk,
                Err(reference) => return Ok((length,
                    Entry { kind: SELF_REFERENCE, size: 0, crc: 0, reference }, Vec::new())),
            };
            let compressed = deflater.encode(&hunk)?;
            let lzma = if maximum {
                // CHD uses raw LZMA1 with default lc/lp/pb and a known decoded length.
                raw_lzma(&hunk, lzma_options)?
            } else {
                Vec::new()
            };
            let (mut kind, mut data) = if maximum && lzma.len() < compressed.len().min(hunk_size) {
                (LZMA, lzma.as_slice())
            } else if compressed.len() < hunk_size {
                (DEFLATE, compressed)
            } else {
                (STORED, &hunk[..])
            };
            let cd = cd_deflater.as_mut().map(|deflater| cd_blocks(&hunk, deflater, lzma_options)).transpose()?;
            if let Some((cd_kind, cd_data)) = &cd {
                if cd_data.len() < data.len() {
                    kind = *cd_kind;
                    data = cd_data;
                }
            }
            let entry = Entry { kind, size: data.len() as u32, crc: crc16(0xffff, &hunk), reference: 0 };
            Ok((length, entry, data.to_vec()))
        } }, |(length, entry, data)| {
            output.write_all(&data)?;
            let mut record = [0; 12];
            record[0] = entry.kind;
            record[1..4].copy_from_slice(&entry.size.to_be_bytes()[1..]);
            let location = if entry.kind == SELF_REFERENCE { u64::from(entry.reference) } else { offset };
            record[4..10].copy_from_slice(&location.to_be_bytes()[2..]);
            record[10..].copy_from_slice(&entry.crc.to_be_bytes());
            map_crc = crc16(map_crc, &record);
            offset += u64::from(entry.size);
            entries.push(entry);
            progress.advance(length);
            Ok(())
        })?;
        progress.check()?;
    }
    let map_offset = offset;
    let length_bits = (usize::BITS - hunk_size.leading_zeros()) as u8;
    let max_reference = entries.iter().map(|entry| entry.reference).max().unwrap_or(0);
    let reference_bits = (u32::BITS - max_reference.leading_zeros()) as u8;
    let mut map = BitWriter::default();
    // The canonical tree uses 16 symbols of length four. A single tree run specifies all 16.
    for nibble in [1, 4, 13] {
        map.write(nibble, 4);
    }
    for entry in &entries {
        map.write(u32::from(entry.kind), 4);
    }
    for entry in entries {
        if entry.kind == SELF_REFERENCE {
            map.write(entry.reference, reference_bits);
        } else {
            if entry.kind < STORED {
                map.write(entry.size, length_bits);
            }
            map.write(u32::from(entry.crc), 16);
        }
    }
    output.write_all(&(map.bytes.len() as u32).to_be_bytes())?;
    output.write_all(&data_start.to_be_bytes()[2..])?;
    output.write_all(&map_crc.to_be_bytes())?;
    output.write_all(&[length_bits, reference_bits, 0, 0])?;
    output.write_all(&map.bytes)?;

    let raw_hash = raw_hash.finalize();
    let mut combined = Sha1::new();
    combined.update(raw_hash);
    metadata_hashes.sort_unstable();
    for record in metadata_hashes {
        combined.update(record);
    }
    output.rewind()?;
    output.write_all(b"MComprHD")?;
    output.write_all(&(HEADER as u32).to_be_bytes())?;
    output.write_all(&5u32.to_be_bytes())?;
    output.write_all(b"zlib")?;
    output.write_all(if maximum { b"lzma" } else { &[0; 4] })?;
    output.write_all(if unit == CD_UNIT { b"cdzlcdlz" } else { &[0; 8] })?;
    output.write_all(&logical.to_be_bytes())?;
    output.write_all(&map_offset.to_be_bytes())?;
    output.write_all(&HEADER.to_be_bytes())?;
    output.write_all(&(hunk_size as u32).to_be_bytes())?;
    output.write_all(&(unit as u32).to_be_bytes())?;
    output.write_all(&raw_hash)?;
    output.write_all(&combined.finalize())?;
    output.write_all(&[0; 20])
}
