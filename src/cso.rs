use std::{hash::{DefaultHasher, Hasher}, io::{self, Read, Seek, SeekFrom, Write}, num::NonZeroU64};

use crate::{invalid, Deflater};

const SECTOR: usize = 2048;
const STORED: u32 = 1 << 31;
const CACHE_SLOTS: usize = 2048;

struct Sector {
    bytes: [u8; SECTOR],
    compressed: Vec<u8>,
}

pub fn encode(mut input: impl Read + Seek, output: &mut (impl Write + Seek)) -> io::Result<()> {
    let size = input.seek(SeekFrom::End(0))?;
    if size == 0 || size % SECTOR as u64 != 0 || size > 16 * 1024 * 1024 * 1024 {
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
    let mut sector = [0; SECTOR];
    let mut cache: Vec<Option<Sector>> = (0..CACHE_SLOTS).map(|_| None).collect();
    let mut deflater = Deflater::new(8, SECTOR);
    let mut deflater_max = Deflater::new(9, SECTOR);
    let options = zopfli::Options {
        iteration_count: NonZeroU64::new(5).unwrap(),
        ..Default::default()
    };
    let alignment = 1usize << shift;
    let mut position = data_start;
    for _ in 0..sectors {
        input.read_exact(&mut sector)?;
        let aligned = position.next_multiple_of(alignment as u64);
        output.write_all(&[0; 16][..(aligned - position) as usize])?;
        let offset = (aligned >> shift) as u32;
        let mut hash = DefaultHasher::new();
        hash.write(&sector);
        let slot = &mut cache[(hash.finish() as usize) % CACHE_SLOTS];
        if slot.as_ref().is_none_or(|entry| entry.bytes != sector) {
            let base = deflater.encode(&sector)?;
            let max = deflater_max.encode(&sector)?;
            let mut zopfli = Vec::with_capacity(SECTOR);
            zopfli::compress(options, zopfli::Format::Deflate, sector.as_slice(), &mut zopfli)?;
            let best = [base, max, zopfli.as_slice()].into_iter().min_by_key(|bytes| bytes.len()).unwrap();
            let compressed = if best.len().next_multiple_of(alignment) < SECTOR { best.to_vec() } else { Vec::new() };
            *slot = Some(Sector { bytes: sector, compressed });
        }
        let compressed = &slot.as_ref().unwrap().compressed;
        let bytes = if compressed.is_empty() {
            index.push(offset | STORED);
            sector.as_slice()
        } else {
            index.push(offset);
            compressed.as_slice()
        };
        output.write_all(bytes)?;
        position = aligned + bytes.len() as u64;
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
