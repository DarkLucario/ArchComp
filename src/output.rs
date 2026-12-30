//! Output file creation, cleanup, and smallest-candidate selection.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufWriter, Seek, Write},
    path::Path,
    sync::mpsc,
};

use crate::{progress::PassProgress, workers};

const BUFFER_SIZE: usize = 256 * 1024;

/// Creates `output`, which must not exist, and removes it again if encoding fails.
pub(crate) fn write_output(
    output: &Path,
    encode: impl FnOnce(&mut BufWriter<File>) -> io::Result<()>,
) -> io::Result<()> {
    let output_file = OpenOptions::new().read(true).write(true).create_new(true).open(output)?;
    let mut writer = BufWriter::with_capacity(BUFFER_SIZE, output_file);
    let result = encode(&mut writer)
        .and_then(|()| writer.flush())
        .and_then(|()| writer.get_ref().sync_all());
    drop(writer);
    if result.is_err() {
        let _ = fs::remove_file(output);
    }
    result
}

/// Creates an unnamed file beside `path`, so candidates use the same volume as the output.
fn temporary_candidate(path: &Path) -> io::Result<File> {
    let folder = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    tempfile::tempfile_in(folder)
}

/// Encodes a fast and a maximum-effort archive concurrently and keeps the smaller one.
pub(crate) fn compare_archives(
    input: &Path,
    path: &Path,
    output: &mut BufWriter<File>,
    progress: &mut PassProgress<'_>,
    encode: impl Fn(&Path, &mut BufWriter<File>, bool, &mut PassProgress<'_>) -> io::Result<()>
        + Copy
        + Send
        + 'static,
) -> io::Result<()> {
    // Both files are empty, and only the workers write until both candidates finish.
    let primary = output.get_ref().try_clone()?;
    let candidate = temporary_candidate(path)?;
    let report_progress = progress.is_reporting();
    let (sender, receiver) = mpsc::channel();
    let mut pending = Vec::new();
    for (index, file) in [primary, candidate].into_iter().enumerate() {
        let input = input.to_owned();
        let sender = sender.clone();
        pending.push(workers::submit(move || {
            let mut report = |_, _, done, total| {
                let _ = sender.send((index, done, total));
            };
            let mut pass = PassProgress::new(report_progress.then_some(&mut report), 1);
            let mut writer = BufWriter::with_capacity(BUFFER_SIZE, file);
            encode(&input, &mut writer, index == 1, &mut pass)?;
            writer.into_inner().map_err(|error| error.into_error())
        })?);
    }
    drop(sender);
    // Each candidate processes the same payload, so each contributes half the work.
    const SCALE: u64 = 100_000;
    progress.begin(2 * SCALE);
    let mut completed = [0; 2];
    for (index, done, total) in receiver {
        let fraction = if total == 0 {
            SCALE
        } else {
            ((done as u128 * SCALE as u128) / total as u128) as u64
        };
        let change = fraction.saturating_sub(completed[index]);
        completed[index] += change;
        progress.advance(change as usize);
    }
    let mut finished = pending.into_iter().map(workers::result);
    let baseline = finished.next().unwrap();
    let candidate = finished.next().unwrap();
    baseline?;
    replace_if_smaller(output, &mut candidate?)
}

/// Encodes another candidate and replaces `output` with it when it is smaller.
pub(crate) fn keep_smaller(
    output: &mut BufWriter<File>,
    path: &Path,
    encode_candidate: impl FnOnce(&mut BufWriter<File>) -> io::Result<()>,
) -> io::Result<()> {
    let mut candidate = BufWriter::with_capacity(BUFFER_SIZE, temporary_candidate(path)?);
    encode_candidate(&mut candidate)?;
    candidate.flush()?;
    replace_if_smaller(output, candidate.get_mut())
}

pub(crate) fn replace_if_smaller(
    output: &mut BufWriter<File>,
    candidate: &mut File,
) -> io::Result<()> {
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
