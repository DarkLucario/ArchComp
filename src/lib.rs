use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufReader, BufWriter, Seek, Write},
    path::Path,
};

use flate2::{Compress, Compression, FlushCompress, Status};

mod archive;
mod chd;
mod cso;
mod rvz;

#[cfg(target_os = "android")]
mod android;

pub enum Format {
    Zip,
    SevenZ,
    Cso,
    ChdCd,
    ChdDvd,
    Rvz,
}

impl Format {
    pub fn parse(name: &str) -> io::Result<Self> {
        match name {
            "zip" => Ok(Self::Zip),
            "7z" => Ok(Self::SevenZ),
            "cso" => Ok(Self::Cso),
            "chd-cd" => Ok(Self::ChdCd),
            "chd-dvd" => Ok(Self::ChdDvd),
            "rvz" => Ok(Self::Rvz),
            _ => Err(invalid("Choose zip, 7z, cso, chd-cd, chd-dvd, or rvz.")),
        }
    }
}

pub fn cue_files(input: &Path) -> io::Result<Vec<String>> {
    chd::cue_files(input)
}

pub fn encode(format: Format, input: &Path, output: &Path) -> io::Result<()> {
    let output_file = OpenOptions::new().read(true).write(true).create_new(true).open(output)?;
    let mut writer = BufWriter::with_capacity(256 * 1024, output_file);
    let result = (|| {
        match format {
            Format::Zip => {
                archive::zip(input, &mut writer, Some(7))?;
                keep_smaller(&mut writer, output, |candidate| archive::zip(input, candidate, Some(24)))?;
                if input.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("zip")) {
                    // The baseline pass has already verified all of the original entries.
                    let mut original = File::open(input)?;
                    replace_if_smaller(&mut writer, &mut original)?;
                } else if input.metadata()?.len() < writer.get_ref().metadata()?.len() {
                    keep_smaller(&mut writer, output, |candidate| archive::zip(input, candidate, None))?;
                }
                Ok(())
            }
            Format::SevenZ => {
                archive::sevenz(input, &mut writer, false)?;
                keep_smaller(&mut writer, output, |candidate| archive::sevenz(input, candidate, true))
            }
            Format::Cso => cso::encode(BufReader::with_capacity(256 * 1024, File::open(input)?), &mut writer),
            Format::ChdCd => chd::encode_cd(input, &mut writer),
            Format::ChdDvd => {
                chd::encode_dvd(input, &mut writer, 16 * 1024, false)?;
                keep_smaller(&mut writer, output, |candidate| chd::encode_dvd(input, candidate, 256 * 1024, true))
            }
            Format::Rvz => {
                let source = BufReader::new(File::open(input)?);
                rvz::encode(source, &mut writer, rvz::Codec::Zstd)?;
                keep_smaller(&mut writer, output, |candidate| {
                    rvz::encode(BufReader::new(File::open(input)?), candidate, rvz::Codec::Lzma2)
                })
            }
        }?;
        writer.flush()?;
        writer.get_ref().sync_all()
    })();
    drop(writer);
    if result.is_err() {
        let _ = fs::remove_file(output);
    }
    result
}

fn keep_smaller(
    output: &mut BufWriter<File>,
    path: &Path,
    encode_candidate: impl FnOnce(&mut BufWriter<File>) -> io::Result<()>,
) -> io::Result<()> {
    let folder = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut candidate = BufWriter::with_capacity(256 * 1024, tempfile::tempfile_in(folder)?);
    encode_candidate(&mut candidate)?;
    candidate.flush()?;
    replace_if_smaller(output, candidate.get_mut())
}

fn replace_if_smaller(output: &mut BufWriter<File>, candidate: &mut File) -> io::Result<()> {
    output.flush()?;
    let size = candidate.metadata()?.len();
    if size < output.get_ref().metadata()?.len() {
        candidate.rewind()?;
        output.rewind()?;
        io::copy(candidate, output)?;
        output.flush()?;
        output.get_ref().set_len(size)?;
    }
    Ok(())
}

pub(crate) fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

struct Deflater {
    encoder: Compress,
    output: Vec<u8>,
}

impl Deflater {
    fn new(level: u32, maximum_input: usize) -> Self {
        Self {
            encoder: Compress::new(Compression::new(level), false),
            output: Vec::with_capacity(maximum_input + maximum_input / 1000 + 256),
        }
    }

    fn encode(&mut self, bytes: &[u8]) -> io::Result<&[u8]> {
        self.encoder.reset();
        self.output.clear();
        let status = self.encoder.compress_vec(bytes, &mut self.output, FlushCompress::Finish)?;
        if status != Status::StreamEnd {
            return Err(io::Error::other("Deflate exceeded the block output buffer."));
        }
        Ok(&self.output)
    }
}
