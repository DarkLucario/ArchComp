//! ZIP and solid 7z archives.

use std::{
    cell::RefCell,
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Seek, Write},
    path::Path,
};

use sevenz_rust2::{
    encoder_options::{FastLzma2Options, Lzma2Options},
    ArchiveEntry, ArchiveWriter, SourceReader,
};
use zip::{write::SimpleFileOptions, CompressionMethod, ZipArchive, ZipWriter};

use crate::{invalid, progress::PassProgress};

const MAXIMUM_7Z_FILES: usize = 128;

pub fn is_zip(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("zip"))
}

/// Writes one file, or every entry of an existing ZIP, at `level`. No level stores the bytes.
pub fn zip(
    input: &Path,
    output: &mut (impl Write + Seek),
    level: Option<i64>,
    progress: &mut PassProgress<'_>,
) -> io::Result<()> {
    let mut writer = ZipWriter::new(output);
    let mut source = BufReader::with_capacity(128 * 1024, File::open(input)?);
    let opts = SimpleFileOptions::default()
        .compression_method(if level.is_some() {
            CompressionMethod::Deflated
        } else {
            CompressionMethod::Stored
        })
        .compression_level(level);
    if is_zip(input) {
        let mut archive = ZipArchive::new(source).map_err(io::Error::other)?;
        if progress.is_reporting() {
            let mut total = 0u64;
            for index in 0..archive.len() {
                let entry = archive.by_index_raw(index).map_err(io::Error::other)?;
                if !entry.is_dir() {
                    total = total
                        .checked_add(entry.size())
                        .ok_or_else(|| invalid("ZIP is too large."))?;
                }
            }
            progress.begin(total);
        }
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index).map_err(io::Error::other)?;
            if entry.encrypted() || entry.is_symlink() || entry.enclosed_name().is_none() {
                return Err(invalid("This ZIP contains an encrypted or unsupported entry."));
            }
            let name = std::str::from_utf8(entry.name_raw())
                .map_err(|_| invalid("ZIP entry name is not UTF-8."))?;
            if entry.is_dir() {
                writer
                    .add_directory(name, SimpleFileOptions::default())
                    .map_err(io::Error::other)?;
            } else {
                writer
                    .start_file(name, opts.large_file(entry.size() >= u32::MAX as u64))
                    .map_err(io::Error::other)?;
                copy(&mut entry, &mut writer, progress)?;
            }
        }
    } else {
        let size = source.get_ref().metadata()?.len();
        progress.begin(size);
        let name = input
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| invalid("Filename is not UTF-8."))?;
        writer
            .start_file(name, opts.large_file(size >= u32::MAX as u64))
            .map_err(io::Error::other)?;
        copy(&mut source, &mut writer, progress)?;
    }
    writer.finish().map_err(io::Error::other)?;
    Ok(())
}

fn copy(
    source: &mut impl Read,
    output: &mut impl Write,
    progress: &mut PassProgress<'_>,
) -> io::Result<()> {
    if !progress.is_reporting() {
        io::copy(source, output)?;
        return Ok(());
    }
    let mut buffer = [0; 64 * 1024];
    loop {
        let size = match source.read(&mut buffer) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            result => result?,
        };
        if size == 0 {
            return Ok(());
        }
        output.write_all(&buffer[..size])?;
        progress.advance(size);
    }
}

struct ReportingReader<R, F> {
    source: R,
    on_read: F,
}

impl<R: Read, F: FnMut(usize)> Read for ReportingReader<R, F> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let size = self.source.read(buffer)?;
        (self.on_read)(size);
        Ok(size)
    }
}

/// Rejects an output inside the input folder, where the archive would include itself.
pub fn check_output_folder(input: &Path, output: &Path) -> io::Result<()> {
    let folder = output.parent().filter(|folder| !folder.as_os_str().is_empty());
    if input.is_dir() && input.canonicalize()? == folder.unwrap_or(Path::new(".")).canonicalize()? {
        return Err(invalid("Choose an output outside the input folder."));
    }
    Ok(())
}

/// Writes a file, or the regular files directly inside a folder, to one solid 7z archive.
pub fn sevenz(
    input: &Path,
    output: &mut (impl Write + Seek),
    maximum: bool,
    progress: &mut PassProgress<'_>,
) -> io::Result<()> {
    let mut paths = if input.is_dir() {
        fs::read_dir(input)?
            .map(|entry| {
                let entry = entry?;
                if !entry.file_type()?.is_file() {
                    return Err(invalid("7z input must contain only regular files."));
                }
                Ok(entry.path())
            })
            .collect::<io::Result<Vec<_>>>()?
    } else {
        vec![input.to_owned()]
    };
    if paths.is_empty() || paths.len() > MAXIMUM_7Z_FILES {
        return Err(invalid("Choose between 1 and 128 files for solid 7z."));
    }
    paths.sort();
    let mut entries = Vec::new();
    let progress = RefCell::new(progress);
    let mut sources = Vec::new();
    let mut total_size = 0u64;
    let mut largest_file = 0u64;
    let mut previous_prefix = Vec::with_capacity(32 * 1024);
    let mut related = false;
    for path in paths {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| invalid("Filename is not UTF-8."))?;
        let mut file = BufReader::with_capacity(32 * 1024, File::open(&path)?);
        let size = file.get_ref().metadata()?.len();
        total_size = total_size.saturating_add(size);
        largest_file = largest_file.max(size);
        let prefix = file.fill_buf()?;
        related |= [0, 16 * 1024].into_iter().any(|offset| {
            let range = offset..offset + 4096;
            prefix.get(range.clone()).is_some_and(|sample| {
                Some(sample) == previous_prefix.get(range)
                    && sample.iter().any(|&byte| byte != sample[0])
            })
        });
        previous_prefix.clear();
        previous_prefix.extend_from_slice(prefix);
        entries.push(ArchiveEntry::from_path(&path, name.to_owned()));
        sources.push(SourceReader::new(ReportingReader {
            source: file,
            on_read: |size| progress.borrow_mut().advance(size),
        }));
    }
    let mut writer = ArchiveWriter::new(output).map_err(io::Error::other)?;
    let method = if maximum {
        let dictionary = total_size.clamp(4096, 32 << 20).next_power_of_two() as u32;
        let mut options = Lzma2Options::from_level(9);
        options.set_dictionary_size(dictionary);
        options.set_nice_len(273);
        options.into()
    } else if related {
        // Keep one continuous history across adjacent revisions so matches can span whole ROMs.
        let dictionary = largest_file
            .saturating_add(64 * 1024)
            .min(total_size)
            .clamp(4096, 16 << 20)
            .next_power_of_two() as u32;
        let mut options = Lzma2Options::from_level(1);
        options.set_dictionary_size(dictionary);
        options.into()
    } else {
        // The two solid candidates already run in the shared compression pool.
        let mut options = FastLzma2Options::new(4, 1);
        options.dictionary_override =
            Some(total_size.clamp(4096, 4 << 20).next_power_of_two() as u32);
        options.into()
    };
    writer.set_content_methods(vec![method]);
    progress.borrow_mut().begin(total_size);
    writer.push_archive_entries(entries, sources).map_err(io::Error::other)?;
    writer.finish().map_err(io::Error::other)?;
    Ok(())
}
