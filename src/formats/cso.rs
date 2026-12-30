//! CSO (CISO v1): independently deflated 2048-byte sectors behind an offset index.

use std::{
    hash::{DefaultHasher, Hasher},
    io::{self, Read, Seek, SeekFrom, Write},
    num::NonZeroU64,
    sync::{Arc, OnceLock},
};

use crate::{deflate::Deflater, invalid, progress::PassProgress, workers};

const MAXIMUM_SIZE: u64 = 16 * 1024 * 1024 * 1024;
const SECTOR: usize = 2048;
const STORED: u32 = 1 << 31;
const CACHE_SLOTS: usize = 2048;
const BATCH_SECTORS: usize = workers::LIMIT * 32;

struct Sector {
    bytes: [u8; SECTOR],
    compressed: OnceLock<Vec<u8>>,
}

pub fn encode(
    mut input: impl Read + Seek,
    output: &mut (impl Write + Seek),
    progress: &mut PassProgress<'_>,
) -> io::Result<()> {
    let size = input.seek(SeekFrom::End(0))?;
    if size == 0 || size % SECTOR as u64 != 0 || size > MAXIMUM_SIZE {
        return Err(invalid("CSO expects a nonempty ISO of whole 2048-byte sectors up to 16 GiB."));
    }
    input.rewind()?;

    let sectors = size / SECTOR as u64;
    let data_start = 24 + 4 * (sectors + 1);
    let shift = (0..=4)
        .find(|shift| (data_start + size + 15) >> shift < u64::from(STORED))
        .ok_or_else(|| invalid("ISO exceeds the CSO index range."))?;

    output.seek(SeekFrom::Start(data_start))?;
    let mut index = Vec::with_capacity(sectors as usize + 1);
    let mut cache: Vec<Option<Arc<Sector>>> = vec![None; CACHE_SLOTS];
    let options =
        zopfli::Options { iteration_count: NonZeroU64::new(5).unwrap(), ..Default::default() };
    let alignment = 1usize << shift;
    let mut position = data_start;
    progress.begin(size);
    for start in (0..sectors).step_by(BATCH_SECTORS) {
        let mut ordered = Vec::new();
        let mut missing = Vec::new();
        for _ in start..sectors.min(start + BATCH_SECTORS as u64) {
            let mut bytes = [0; SECTOR];
            input.read_exact(&mut bytes)?;
            let mut hash = DefaultHasher::new();
            hash.write(&bytes);
            let slot = &mut cache[(hash.finish() as usize) % CACHE_SLOTS];
            if let Some(sector) = slot.as_ref().filter(|entry| entry.bytes == bytes) {
                ordered.push(Arc::clone(sector));
            } else {
                let sector = Arc::new(Sector { bytes, compressed: OnceLock::new() });
                *slot = Some(Arc::clone(&sector));
                ordered.push(Arc::clone(&sector));
                missing.push(sector);
            }
        }
        workers::ordered(
            missing,
            || (Deflater::new(8, SECTOR), Deflater::new(9, SECTOR)),
            move |(deflater, deflater_max), sector| {
                let base = deflater.encode(&sector.bytes)?;
                let max = deflater_max.encode(&sector.bytes)?;
                let mut zopfli = Vec::with_capacity(SECTOR);
                zopfli::compress(
                    options,
                    zopfli::Format::Deflate,
                    sector.bytes.as_slice(),
                    &mut zopfli,
                )?;
                let best = [base, max, zopfli.as_slice()]
                    .into_iter()
                    .min_by_key(|bytes| bytes.len())
                    .unwrap();
                let compressed = if best.len().next_multiple_of(alignment) < SECTOR {
                    best.to_vec()
                } else {
                    Vec::new()
                };
                sector
                    .compressed
                    .set(compressed)
                    .map_err(|_| io::Error::other("CSO sector was compressed twice."))
            },
            |()| Ok(()),
        )?;
        for sector in ordered {
            let aligned = position.next_multiple_of(alignment as u64);
            output.write_all(&[0; 16][..(aligned - position) as usize])?;
            let offset = (aligned >> shift) as u32;
            let compressed = sector
                .compressed
                .get()
                .ok_or_else(|| io::Error::other("CSO sector is missing."))?;
            let bytes = if compressed.is_empty() {
                index.push(offset | STORED);
                sector.bytes.as_slice()
            } else {
                index.push(offset);
                compressed.as_slice()
            };
            output.write_all(bytes)?;
            position = aligned + bytes.len() as u64;
            progress.advance(SECTOR);
        }
    }
    let aligned = position.next_multiple_of(alignment as u64);
    output.write_all(&[0; 16][..(aligned - position) as usize])?;
    index.push((aligned >> shift) as u32);

    output.rewind()?;
    output.write_all(b"CISO")?;
    output.write_all(&24u32.to_le_bytes())?;
    output.write_all(&size.to_le_bytes())?;
    output.write_all(&(SECTOR as u32).to_le_bytes())?;
    output.write_all(&[1, shift as u8, 0, 0])?;
    for entry in index {
        output.write_all(&entry.to_le_bytes())?;
    }
    Ok(())
}
