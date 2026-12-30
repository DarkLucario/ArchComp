//! Lossless ROM and disc-image compression.
//!
//! [`encode`] converts one input to a [`Format`]. Encoders live in `formats`; the remaining
//! modules hold the infrastructure they share.

use std::{
    fs::File,
    io::{self, BufReader, BufWriter},
    path::Path,
};

mod deflate;
mod formats;
mod lzma;
mod output;
mod progress;
mod workers;

#[cfg(target_os = "android")]
mod android;

use formats::{chd, cso, rvz, sevenz, zip};
use output::{encode_both, replace_if_smaller, write_output};
use progress::{Progress, ProgressCallback};

/// LZMA models tried for 7z. Text and 8-bit code suit the first, and 32-bit code the second.
const SEVENZ_MODELS: [lzma::Model; 2] = [[4, 0], [2, 2]];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

/// Lists the track files that a CUE sheet refers to, without duplicates.
pub fn cue_files(input: &Path) -> io::Result<Vec<String>> {
    chd::cue_files(input)
}

/// Encodes `input` to a new file at `output`. An existing output is never overwritten.
pub fn encode(format: Format, input: &Path, output: &Path) -> io::Result<()> {
    encode_with_progress(format, input, output, None)
}

fn encode_with_progress(
    format: Format,
    input: &Path,
    output: &Path,
    report: Option<ProgressCallback<'_>>,
) -> io::Result<()> {
    if format == Format::SevenZ {
        sevenz::check_output_folder(input, output)?;
    }
    let mut progress = Progress::new(report);
    write_output(output, |writer| match format {
        Format::Zip => encode_zip(input, writer, &mut progress),
        Format::SevenZ => {
            encode_both(input, output, writer, &mut progress, SEVENZ_MODELS, sevenz::encode)
        }
        Format::Cso => cso::encode(open(input)?, writer, &mut progress),
        Format::ChdCd => chd::encode_cd(input, writer, &mut progress),
        Format::ChdDvd => chd::encode_dvd(open(input)?, writer, &mut progress),
        Format::Rvz => rvz::encode(open(input)?, writer, &mut progress),
    })
}

fn open(input: &Path) -> io::Result<BufReader<File>> {
    Ok(BufReader::with_capacity(256 * 1024, File::open(input)?))
}

fn encode_zip(
    input: &Path,
    writer: &mut BufWriter<File>,
    progress: &mut Progress<'_>,
) -> io::Result<()> {
    zip::encode(input, writer, progress)?;
    if zip::is_zip(input) {
        // Every entry has been read and checked, so the original is safe to keep.
        replace_if_smaller(writer, &mut File::open(input)?)?;
    }
    Ok(())
}

#[cfg(all(target_os = "android", feature = "direct-read-probe"))]
fn encode_rvz_file(input: File, output: &Path, report: ProgressCallback<'_>) -> io::Result<()> {
    let mut pass = Progress::new(Some(report));
    write_output(output, |writer| rvz::encode(BufReader::new(input), writer, &mut pass))
}

pub(crate) fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}
