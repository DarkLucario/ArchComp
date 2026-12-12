use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufReader, BufWriter, Seek, Write},
    path::Path,
    sync::{atomic::{AtomicBool, Ordering}, mpsc, Arc},
    time::{Duration, Instant},
};

use flate2::{Compress, Compression, FlushCompress, Status};

mod archive;
mod chd;
mod cso;
mod rvz;
mod workers;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Zip,
    Cso,
    ChdCd,
    ChdDvd,
    Rvz,
}

pub fn cue_files(input: &Path) -> io::Result<Vec<String>> {
    chd::cue_files(input)
}

pub(crate) fn encode(format: Format, input: &Path, output: &Path, progress: &crate::archive::Progress) -> io::Result<()> {
    let cancel = Arc::clone(&progress.cancel);
    let mut report = |pass: u32, passes: u32, done: u64, total: u64| {
        let units = 1_000u64;
        let fraction = if total == 0 { units } else { (done as u128 * units as u128 / total as u128) as u64 };
        progress.total.store(u64::from(passes) * units, Ordering::Relaxed);
        progress.done.store(u64::from(pass.saturating_sub(1)) * units + fraction.min(units), Ordering::Relaxed);
        progress.set_name(&format!("Pass {pass} of {passes}"));
    };
    encode_with_progress(format, input, output, Some(&mut report), cancel)
}

pub(crate) type ProgressCallback<'a> = &'a mut dyn FnMut(u32, u32, u64, u64);

fn encode_with_progress(
    format: Format, input: &Path, output: &Path, report: Option<ProgressCallback<'_>>, cancel: Arc<AtomicBool>,
) -> io::Result<()> {
    let passes = if matches!(format, Format::ChdDvd) { 2 } else { 1 };
    let mut pass = PassProgress { report,
        cancel, number: 1, passes, done: 0, total: 0, last_update: Instant::now() };
    write_output(output, |writer| {
        pass.check()?;
        match format {
            Format::Zip => {
                compare_archives(input, output, writer, &mut pass, |input, output, maximum, progress| {
                    archive::zip(input, output, Some(if maximum { 24 } else { 7 }), progress)
                })?;
                if input.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("zip")) {
                    // The baseline pass has already verified all of the original entries.
                    let mut original = File::open(input)?;
                    replace_if_smaller(writer, &mut original)?;
                } else if input.metadata()?.len() < writer.get_ref().metadata()?.len() {
                    pass.number = 2;
                    keep_smaller(writer, output, |candidate| archive::zip(input, candidate, None, &mut pass))?;
                }
                Ok(())
            }
            Format::Cso => cso::encode(BufReader::with_capacity(256 * 1024, File::open(input)?), writer, &mut pass),
            Format::ChdCd => chd::encode_cd(input, writer, &mut pass),
            Format::ChdDvd => {
                chd::encode_dvd(input, writer, 16 * 1024, false, &mut pass)?;
                pass.number = 2;
                keep_smaller(writer, output, |candidate| chd::encode_dvd(input, candidate, 256 * 1024, true, &mut pass))
            }
            Format::Rvz => rvz::encode(BufReader::new(File::open(input)?), writer, &mut pass),
        }
    })
}

fn write_output(
    output: &Path, encode: impl FnOnce(&mut BufWriter<File>) -> io::Result<()>,
) -> io::Result<()> {
    let output_file = OpenOptions::new().read(true).write(true).create_new(true).open(output)?;
    let mut writer = BufWriter::with_capacity(256 * 1024, output_file);
    let result = encode(&mut writer)
        .and_then(|()| writer.flush())
        .and_then(|()| writer.get_ref().sync_all());
    drop(writer);
    if result.is_err() {
        let _ = fs::remove_file(output);
    }
    result
}

pub(crate) struct PassProgress<'a> {
    report: Option<ProgressCallback<'a>>,
    cancel: Arc<AtomicBool>,
    number: u32,
    passes: u32,
    done: u64,
    total: u64,
    last_update: Instant,
}

impl PassProgress<'_> {
    pub(crate) fn check(&self) -> io::Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"))
        } else {
            Ok(())
        }
    }

    pub(crate) fn begin(&mut self, total: u64) {
        self.total = total;
        self.done = 0;
        self.emit(0, total);
    }

    pub(crate) fn advance(&mut self, size: usize) {
        if self.report.is_none() || self.done == self.total { return; }
        self.done = self.done.saturating_add(size as u64).min(self.total);
        if self.done == self.total {
            self.emit(0, 0);
        } else if self.last_update.elapsed() >= Duration::from_millis(300) {
            self.emit(self.done, self.total);
        }
    }

    fn emit(&mut self, done: u64, total: u64) {
        if let Some(report) = &mut self.report {
            report(self.number, self.passes, done, total);
            self.last_update = Instant::now();
        }
    }
}

fn temporary_candidate(path: &Path) -> io::Result<File> {
    let folder = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    tempfile::tempfile_in(folder)
}

fn compare_archives(
    input: &Path,
    path: &Path,
    output: &mut BufWriter<File>,
    progress: &mut PassProgress<'_>,
    encode: impl Fn(&Path, &mut BufWriter<File>, bool, &mut PassProgress<'_>) -> io::Result<()>
        + Copy + Send + 'static,
) -> io::Result<()> {
    // Both files are empty, and only the workers write until both candidates finish.
    let primary = output.get_ref().try_clone()?;
    let candidate = temporary_candidate(path)?;
    let report_progress = progress.report.is_some();
    let cancel = Arc::clone(&progress.cancel);
    let (sender, receiver) = mpsc::channel();
    let mut pending = Vec::new();
    for (index, file) in [primary, candidate].into_iter().enumerate() {
        let input = input.to_owned();
        let sender = sender.clone();
        let worker_cancel = Arc::clone(&cancel);
        pending.push(workers::submit(move || {
            let mut report = |_, _, done, total| { let _ = sender.send((index, done, total)); };
            let mut pass = PassProgress {
                report: report_progress.then_some(&mut report),
                cancel: worker_cancel,
                number: 1, passes: 1, done: 0, total: 0, last_update: Instant::now(),
            };
            pass.check()?;
            let mut writer = BufWriter::with_capacity(256 * 1024, file);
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
        let fraction = if total == 0 { SCALE } else { ((done as u128 * SCALE as u128) / total as u128) as u64 };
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

fn keep_smaller(
    output: &mut BufWriter<File>,
    path: &Path,
    encode_candidate: impl FnOnce(&mut BufWriter<File>) -> io::Result<()>,
) -> io::Result<()> {
    let mut candidate = BufWriter::with_capacity(256 * 1024, temporary_candidate(path)?);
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
