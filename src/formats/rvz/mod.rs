//! RVZ for GameCube and Wii images, using LZMA2 groups and no partition entries.
//!
//! Wii partitions stay encrypted, so their contents do not compress.

use std::io::{self, Read, Seek, SeekFrom, Write};

use sha1::{Digest, Sha1};

use crate::{invalid, lzma::lzma2, progress::Progress, workers};

mod padding;

const HEADER_SIZE: u64 = 0x48 + 0xdc;
const COMPRESSED: u32 = 1 << 31;
/// Dolphin accepts larger groups than 2 MiB in multiples of 2 MiB. Larger groups compress better,
/// and cost more memory and time per random read.
const GROUP_SIZE: usize = 8 * 1024 * 1024;

/// Disc data is mostly text, tables and 32-bit code, which more literal context suits.
const MODEL: [u32; 2] = [4, 0];

fn compress(bytes: &[u8]) -> io::Result<Vec<u8>> {
    lzma2(bytes, GROUP_SIZE, MODEL)
}

pub fn encode(
    mut input: impl Read + Seek,
    output: &mut (impl Write + Seek),
    progress: &mut Progress<'_>,
) -> io::Result<()> {
    let size = input.seek(SeekFrom::End(0))?;
    if !(0x80..=16 * 1024 * 1024 * 1024 - 256 * 1024).contains(&size) {
        return Err(invalid("RVZ expects a GameCube or Wii ISO smaller than 16 GiB."));
    }
    input.rewind()?;
    let mut disc_header = [0; 0x80];
    input.read_exact(&mut disc_header)?;
    let disc_type: u32 = if disc_header[0x18..0x1c] == [0x5d, 0x1c, 0x9e, 0xa3] {
        2
    } else if disc_header[0x1c..0x20] == [0xc2, 0x33, 0x9f, 0x3d] {
        1
    } else {
        return Err(invalid("This ISO has no GameCube or Wii disc signature."));
    };
    input.rewind()?;

    let count = size.div_ceil(GROUP_SIZE as u64) as u32;
    let mut groups = Vec::with_capacity(count as usize * 12);
    output.seek(SeekFrom::Start(HEADER_SIZE))?;
    let mut position = HEADER_SIZE;
    progress.begin(size);
    for start in (0..count).step_by(workers::LIMIT) {
        let mut chunks = Vec::new();
        for index in start..count.min(start + workers::LIMIT as u32) {
            let remaining = size - u64::from(index) * GROUP_SIZE as u64;
            let mut bytes = vec![0; remaining.min(GROUP_SIZE as u64) as usize];
            input.read_exact(&mut bytes)?;
            if index == 0 {
                // These bytes are saved in the disc header and read from there.
                bytes[..0x80].fill(0);
            }
            chunks.push(bytes);
        }
        workers::ordered(
            chunks,
            || (),
            |_, bytes| {
                let length = bytes.len();
                if bytes.iter().all(|&byte| byte == 0) {
                    return Ok((length, None));
                }
                let (bytes, packed_size) = match padding::pack(&bytes) {
                    Some(packed) => {
                        let size = packed.len() as u32;
                        (packed, size)
                    }
                    None => (bytes, 0),
                };
                let encoded = compress(&bytes)?;
                let group = if encoded.len().next_multiple_of(4) < bytes.len().next_multiple_of(4) {
                    (encoded, COMPRESSED, packed_size)
                } else {
                    (bytes, 0, packed_size)
                };
                Ok((length, Some(group)))
            },
            |(length, group)| {
                if let Some((bytes, flag, packed_size)) = group {
                    let aligned = position.next_multiple_of(4);
                    output.write_all(&[0; 3][..(aligned - position) as usize])?;
                    let offset = u32::try_from(aligned / 4)
                        .map_err(|_| invalid("RVZ group offset exceeds the format limit."))?;
                    groups.extend_from_slice(&offset.to_be_bytes());
                    groups.extend_from_slice(&((bytes.len() as u32) | flag).to_be_bytes());
                    output.write_all(&bytes)?;
                    position = aligned + bytes.len() as u64;
                    groups.extend_from_slice(&packed_size.to_be_bytes());
                } else {
                    groups.extend_from_slice(&[0; 12]);
                }
                progress.advance(length);
                Ok(())
            },
        )?;
    }
    let mut raw_region = Vec::with_capacity(24);
    raw_region.extend_from_slice(&0x80u64.to_be_bytes());
    raw_region.extend_from_slice(&(size - 0x80).to_be_bytes());
    raw_region.extend_from_slice(&0u32.to_be_bytes());
    raw_region.extend_from_slice(&count.to_be_bytes());

    let raw_table = compress(&raw_region)?;
    let group_table = compress(&groups)?;
    let raw_offset = position;
    output.write_all(&raw_table)?;
    let group_offset = raw_offset + raw_table.len() as u64;
    output.write_all(&group_table)?;
    let file_size = group_offset + group_table.len() as u64;

    let mut header = Vec::with_capacity(0xdc);
    header.extend_from_slice(&disc_type.to_be_bytes());
    header.extend_from_slice(&4u32.to_be_bytes()); // RVZ LZMA2 method.
    header.extend_from_slice(&9u32.to_be_bytes()); // LZMA2 preset.
    header.extend_from_slice(&(GROUP_SIZE as u32).to_be_bytes());
    header.extend_from_slice(&disc_header);
    header.extend_from_slice(&0u32.to_be_bytes()); // Raw group mode has no partition entries.
    header.extend_from_slice(&0x30u32.to_be_bytes());
    header.extend_from_slice(&HEADER_SIZE.to_be_bytes());
    header.extend_from_slice(&Sha1::digest([]));
    header.extend_from_slice(&1u32.to_be_bytes());
    header.extend_from_slice(&raw_offset.to_be_bytes());
    header.extend_from_slice(&(raw_table.len() as u32).to_be_bytes());
    header.extend_from_slice(&count.to_be_bytes());
    header.extend_from_slice(&group_offset.to_be_bytes());
    header.extend_from_slice(&(group_table.len() as u32).to_be_bytes());
    // LZMA2 dictionary property 24 represents a 16 MiB dictionary.
    header.extend_from_slice(&[1, 24, 0, 0, 0, 0, 0, 0]);
    debug_assert_eq!(header.len(), 0xdc);

    let mut prefix = Vec::with_capacity(0x48);
    prefix.extend_from_slice(b"RVZ\x01");
    prefix.extend_from_slice(&0x0100_0000u32.to_be_bytes());
    prefix.extend_from_slice(&0x0003_0000u32.to_be_bytes());
    prefix.extend_from_slice(&(header.len() as u32).to_be_bytes());
    prefix.extend_from_slice(&Sha1::digest(&header));
    prefix.extend_from_slice(&size.to_be_bytes());
    prefix.extend_from_slice(&file_size.to_be_bytes());
    prefix.extend_from_slice(&Sha1::digest(&prefix));

    output.rewind()?;
    output.write_all(&prefix)?;
    output.write_all(&header)
}
