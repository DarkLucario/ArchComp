//! CD images: CUE tracks as 2448-byte units of sector and empty subchannel data.

use std::{
    fs::File,
    io::{self, BufReader, Read, Seek, SeekFrom, Write},
    path::Path,
};

use super::{cue, ecc, encode, flac::FlacEncoder, Compress, Layout};
use crate::{deflate::Deflater, invalid, lzma::RawLzma, progress::Progress};

pub(super) const SECTOR: usize = 2352;
const SUBCODE: usize = 96;
const UNIT: usize = SECTOR + SUBCODE;
/// More frames per hunk compress better, and cost more memory and time per random read.
const FRAMES: usize = 64;
/// CHD stores lengths in three bytes for hunks of 64 KiB and more, and otherwise in two.
const LENGTH_SKIP: usize = if FRAMES * UNIT < 65536 { 2 } else { 1 };

// Positions in the layout's codec list.
const LZMA: u8 = 0;
const DEFLATE: u8 = 1;
const FLAC: u8 = 2;

struct CdTrack {
    input: BufReader<File>,
    audio: bool,
    sector: usize,
    frames: u64,
    padding: u64,
}

pub fn encode_cd(
    path: &Path,
    output: &mut (impl Write + Seek),
    progress: &mut Progress<'_>,
) -> io::Result<()> {
    let tracks = cue::parse(path)?;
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
            Some(_) => {
                return Err(invalid("Mixed sector sizes in one CUE track file are unsupported."))
            }
            None => total,
        };
        if (i == 0 || tracks[i - 1].file != track.file)
            && (start != 0 || tracks[..i].iter().any(|previous| previous.file == track.file))
        {
            return Err(invalid(
                "Each CUE track file must start at INDEX 01 00:00:00 and be used contiguously.",
            ));
        }
        if end <= start || end > total {
            return Err(invalid("CUE indexes fall outside their track file."));
        }
        let frames = end - start;
        let padding = frames.next_multiple_of(4) - frames;
        logical = logical
            .checked_add((frames + padding) * UNIT as u64)
            .ok_or_else(|| invalid("CD image is too large."))?;
        if logical > 2 * 1024 * 1024 * 1024 {
            return Err(invalid("CD image exceeds 2 GiB."));
        }
        let mut input = BufReader::new(input);
        input.seek(SeekFrom::Start(start * track.sector as u64))?;
        readers.push(CdTrack {
            input,
            audio: track.mode == "AUDIO",
            sector: track.sector,
            frames,
            padding,
        });
        let tag = format!(
            "TRACK:{} TYPE:{} SUBTYPE:NONE FRAMES:{} PREGAP:0 PGTYPE:MODE1 PGSUB:NONE POSTGAP:0\0",
            i + 1,
            track.mode,
            frames
        );
        metadata.push((*b"CHT2", tag.into_bytes()));
    }

    let mut readers = readers.iter_mut();
    let mut current = readers.next();
    let layout = Layout {
        logical,
        unit: UNIT,
        hunk_size: FRAMES * UNIT,
        codecs: &[b"cdlz", b"cdzl", b"cdfl"],
        metadata: &metadata,
    };
    encode(layout, output, progress, Compressor::new, |hunk| {
        for frame in hunk.as_chunks_mut::<UNIT>().0 {
            while current.as_ref().is_some_and(|track| track.frames == 0 && track.padding == 0) {
                current = readers.next();
            }
            if let Some(track) = current.as_mut() {
                if track.frames > 0 {
                    let sector = &mut frame[..track.sector];
                    track.input.read_exact(sector)?;
                    if track.audio {
                        for sample in sector.as_chunks_mut::<2>().0 {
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

struct Compressor {
    deflater: Deflater,
    lzma: RawLzma,
    flac: FlacEncoder,
}

impl Compressor {
    fn new() -> Self {
        const SIZE: usize = FRAMES * SECTOR;
        Self {
            deflater: Deflater::new(9, SIZE),
            lzma: RawLzma::new(SIZE),
            flac: FlacEncoder::new(),
        }
    }
}

impl Compress for Compressor {
    fn compress(&mut self, hunk: &[u8]) -> io::Result<(u8, Vec<u8>)> {
        let mut data = Vec::with_capacity(FRAMES * SECTOR);
        let mut subcode = Vec::with_capacity(FRAMES * SUBCODE);
        for frame in hunk.as_chunks::<UNIT>().0 {
            let (sector, subchannel) = frame.split_at(SECTOR);
            data.extend_from_slice(sector);
            subcode.extend_from_slice(subchannel);
        }
        let mut stripped = [0u8; FRAMES / 8];
        for (index, sector) in data.as_chunks_mut::<SECTOR>().0.iter_mut().enumerate() {
            stripped[index / 8] |= u8::from(ecc::strip(sector)) << (index % 8);
        }

        let deflate = self.deflater.encode(&data)?;
        // Sectors with parity hold data, which never suits FLAC.
        let audio = stripped == [0; FRAMES / 8];
        let flac = if audio { Some(self.flac.encode(&data)?) } else { None };
        // LZMA is slow, and is never this much smaller than Deflate on real audio.
        let (codec, mut encoded) = match flac {
            Some(flac) if flac.len() < deflate.len() / 4 * 3 => (FLAC, flac),
            flac => {
                let lzma = self.lzma.encode(&data)?;
                let (codec, base) =
                    if lzma.len() < deflate.len() { (LZMA, &*lzma) } else { (DEFLATE, deflate) };
                let mut encoded = stripped.to_vec();
                encoded.extend_from_slice(&(base.len() as u32).to_be_bytes()[LENGTH_SKIP..]);
                encoded.extend_from_slice(base);
                match flac {
                    Some(flac) if flac.len() < encoded.len() => (FLAC, flac),
                    _ => (codec, encoded),
                }
            }
        };
        encoded.extend_from_slice(self.deflater.encode(&subcode)?);
        Ok((codec, encoded))
    }
}
