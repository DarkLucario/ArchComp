//! Lossless ROM and disc-image compression.
//!
//! [`encode`] converts one input to a [`Format`]. Encoders live in `formats`; the remaining
//! modules hold the infrastructure they share.

use std::{
    fs::File,
    io::{self, BufReader},
    path::Path,
};

mod deflate;
mod formats;
mod output;
mod progress;
mod workers;

#[cfg(target_os = "android")]
mod android;

use formats::{archive, chd, cso, rvz};
use output::{compare_archives, keep_smaller, replace_if_smaller, write_output};
use progress::{PassProgress, ProgressCallback};

const ZIP_FAST_LEVEL: i64 = 7;
/// Levels above 9 select Zopfli in the `zip` crate.
const ZIP_MAXIMUM_LEVEL: i64 = 24;
const DVD_SMALL_HUNK: usize = 16 * 1024;
const DVD_LARGE_HUNK: usize = 256 * 1024;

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
    let passes = if format == Format::ChdDvd { 2 } else { 1 };
    let mut pass = PassProgress::new(report, passes);
    if format == Format::SevenZ {
        archive::check_output_folder(input, output)?;
    }
    write_output(output, |writer| match format {
        Format::Zip => encode_zip(input, output, writer, &mut pass),
        Format::SevenZ => compare_archives(input, output, writer, &mut pass, archive::sevenz),
        Format::Cso => {
            cso::encode(BufReader::with_capacity(256 * 1024, File::open(input)?), writer, &mut pass)
        }
        Format::ChdCd => chd::encode_cd(input, writer, &mut pass),
        Format::ChdDvd => {
            chd::encode_dvd(input, writer, DVD_SMALL_HUNK, false, &mut pass)?;
            pass.start_pass(2);
            keep_smaller(writer, output, |candidate| {
                chd::encode_dvd(input, candidate, DVD_LARGE_HUNK, true, &mut pass)
            })
        }
        Format::Rvz => rvz::encode(BufReader::new(File::open(input)?), writer, &mut pass),
    })
}

fn encode_zip(
    input: &Path,
    output: &Path,
    writer: &mut io::BufWriter<File>,
    pass: &mut PassProgress<'_>,
) -> io::Result<()> {
    compare_archives(input, output, writer, pass, |input, output, maximum, progress| {
        archive::zip(
            input,
            output,
            Some(if maximum { ZIP_MAXIMUM_LEVEL } else { ZIP_FAST_LEVEL }),
            progress,
        )
    })?;
    if archive::is_zip(input) {
        // The baseline pass has already verified all of the original entries.
        replace_if_smaller(writer, &mut File::open(input)?)
    } else if input.metadata()?.len() < writer.get_ref().metadata()?.len() {
        pass.start_pass(2);
        keep_smaller(writer, output, |candidate| archive::zip(input, candidate, None, pass))
    } else {
        Ok(())
    }
}

#[cfg(all(target_os = "android", feature = "direct-read-probe"))]
fn encode_rvz_file(input: File, output: &Path, report: ProgressCallback<'_>) -> io::Result<()> {
    let mut pass = PassProgress::new(Some(report), 1);
    write_output(output, |writer| rvz::encode(BufReader::new(input), writer, &mut pass))
}

pub(crate) fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}
