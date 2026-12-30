//! CHD v5 containers for CD (CUE + BIN) and DVD (ISO) images.

use std::{
    collections::{hash_map::Entry as MapEntry, HashMap},
    io::{self, Seek, SeekFrom, Write},
};

use sha1::{Digest, Sha1};

use crate::{progress::Progress, workers};

mod cd;
mod cue;
mod dvd;
mod ecc;
mod flac;
mod map;

pub use cd::encode_cd;
pub use cue::cue_files;
pub use dvd::encode_dvd;
use map::{crc16, BitWriter};

const HEADER: u64 = 124;
const BATCH_SIZE: usize = 16 * 1024 * 1024;
const CODEC_SLOTS: usize = 4;
// Hunk kinds below `STORED` are positions in the codec list.
const STORED: u8 = 4;
const SELF_REFERENCE: u8 = 5;

struct Layout<'a> {
    logical: u64,
    unit: usize,
    hunk_size: usize,
    codecs: &'a [&'static [u8; 4]],
    metadata: &'a [([u8; 4], Vec<u8>)],
}

/// Compresses hunks with the codecs of one [`Layout`].
trait Compress {
    /// Returns the position of the codec used and its output.
    fn compress(&mut self, hunk: &[u8]) -> io::Result<(u8, Vec<u8>)>;
}

#[derive(Clone, Copy)]
struct Entry {
    kind: u8,
    size: u32,
    crc: u16,
    reference: u32,
}

fn encode<C: Compress + 'static>(
    layout: Layout<'_>,
    output: &mut (impl Write + Seek),
    progress: &mut Progress<'_>,
    new_compressor: impl Fn() -> C + Clone + Send + 'static,
    mut read_hunk: impl FnMut(&mut [u8]) -> io::Result<()>,
) -> io::Result<()> {
    let Layout { logical, unit, hunk_size, codecs, metadata } = layout;
    output.seek(SeekFrom::Start(HEADER))?;
    let mut metadata_hashes = Vec::new();
    for (i, (tag, bytes)) in metadata.iter().enumerate() {
        let next = if i + 1 < metadata.len() {
            output.stream_position()? + 16 + bytes.len() as u64
        } else {
            0
        };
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
    // A SHA-1 match stands for equal bytes, as it does in the format itself.
    let mut seen: HashMap<[u8; 20], u32> = HashMap::new();
    let mut raw_hash = Sha1::new();
    let mut map_crc = 0xffff;
    let mut offset = data_start;
    progress.begin(logical);
    let hunks_per_batch = (BATCH_SIZE / hunk_size).max(workers::LIMIT);
    for start in (0..count).step_by(hunks_per_batch) {
        let mut hunks = Vec::new();
        for index in start..count.min(start + hunks_per_batch as u64) {
            let mut hunk = vec![0; hunk_size];
            read_hunk(&mut hunk)?;
            let length = (logical - index * hunk_size as u64).min(hunk_size as u64) as usize;
            raw_hash.update(&hunk[..length]);
            let source = match seen.entry(Sha1::digest(&hunk).into()) {
                MapEntry::Occupied(prior) => Err(*prior.get()),
                MapEntry::Vacant(slot) => {
                    slot.insert(index as u32);
                    Ok(hunk)
                }
            };
            hunks.push((length, source));
        }
        let new_compressor = new_compressor.clone();
        workers::ordered(
            hunks,
            new_compressor,
            |compressor, (length, source)| {
                let hunk = match source {
                    Ok(hunk) => hunk,
                    Err(reference) => {
                        let entry = Entry { kind: SELF_REFERENCE, size: 0, crc: 0, reference };
                        return Ok((length, entry, Vec::new()));
                    }
                };
                let crc = crc16(0xffff, &hunk);
                let (mut kind, mut data) = compressor.compress(&hunk)?;
                if data.len() >= hunk.len() {
                    (kind, data) = (STORED, hunk);
                }
                let size = data.len() as u32;
                let entry = Entry { kind, size, crc, reference: 0 };
                Ok((length, entry, data))
            },
            |(length, entry, data)| {
                output.write_all(&data)?;
                let mut record = [0; 12];
                record[0] = entry.kind;
                record[1..4].copy_from_slice(&entry.size.to_be_bytes()[1..]);
                let location =
                    if entry.kind == SELF_REFERENCE { u64::from(entry.reference) } else { offset };
                record[4..10].copy_from_slice(&location.to_be_bytes()[2..]);
                record[10..].copy_from_slice(&entry.crc.to_be_bytes());
                map_crc = crc16(map_crc, &record);
                offset += u64::from(entry.size);
                entries.push(entry);
                progress.advance(length);
                Ok(())
            },
        )?;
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
    for slot in 0..CODEC_SLOTS {
        output.write_all(codecs.get(slot).copied().unwrap_or(&[0; 4]))?;
    }
    output.write_all(&logical.to_be_bytes())?;
    output.write_all(&map_offset.to_be_bytes())?;
    output.write_all(&HEADER.to_be_bytes())?;
    output.write_all(&(hunk_size as u32).to_be_bytes())?;
    output.write_all(&(unit as u32).to_be_bytes())?;
    output.write_all(&raw_hash)?;
    output.write_all(&combined.finalize())?;
    output.write_all(&[0; 20])
}
