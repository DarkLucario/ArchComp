use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, Seek, Write},
    path::Path,
};

use sevenz_rust2::{encoder_options::{FastLzma2Options, Lzma2Options}, ArchiveEntry, ArchiveWriter, SourceReader};
use zip::{write::SimpleFileOptions, CompressionMethod, ZipArchive, ZipWriter};

use crate::invalid;

pub fn zip(input: &Path, output: &mut (impl Write + Seek), level: Option<i64>) -> io::Result<()> {
    let mut writer = ZipWriter::new(output);
    let mut source = BufReader::with_capacity(128 * 1024, File::open(input)?);
    let opts = SimpleFileOptions::default()
        .compression_method(if level.is_some() { CompressionMethod::Deflated } else { CompressionMethod::Stored })
        .compression_level(level);
    if input.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("zip")) {
        let mut archive = ZipArchive::new(source).map_err(io::Error::other)?;
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index).map_err(io::Error::other)?;
            if entry.encrypted() || entry.is_symlink() || entry.enclosed_name().is_none() {
                return Err(invalid("This ZIP contains an encrypted or unsupported entry."));
            }
            let name = std::str::from_utf8(entry.name_raw())
                .map_err(|_| invalid("ZIP entry name is not UTF-8."))?;
            if entry.is_dir() {
                writer.add_directory(name, SimpleFileOptions::default()).map_err(io::Error::other)?;
            } else {
                writer.start_file(name, opts.large_file(entry.size() >= u32::MAX as u64))
                    .map_err(io::Error::other)?;
                io::copy(&mut entry, &mut writer)?;
            }
        }
    } else {
        let size = source.get_ref().metadata()?.len();
        let name = input.file_name().and_then(|name| name.to_str())
            .ok_or_else(|| invalid("Filename is not UTF-8."))?;
        writer.start_file(name, opts.large_file(size >= u32::MAX as u64))
            .map_err(io::Error::other)?;
        io::copy(&mut source, &mut writer)?;
    }
    writer.finish().map_err(io::Error::other)?;
    Ok(())
}

pub fn sevenz(input: &Path, output: &mut (impl Write + Seek), maximum: bool) -> io::Result<()> {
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
    if paths.is_empty() || paths.len() > 128 {
        return Err(invalid("Choose between 1 and 128 files for solid 7z."));
    }
    paths.sort();
    let mut entries = Vec::new();
    let mut sources = Vec::new();
    let mut total_size = 0u64;
    let mut largest_file = 0u64;
    let mut previous_prefix = Vec::with_capacity(32 * 1024);
    let mut related = false;
    for path in paths {
        let name = path.file_name().and_then(|name| name.to_str())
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
        sources.push(SourceReader::new(file));
    }
    let mut writer = ArchiveWriter::new(output).map_err(io::Error::other)?;
    let threads = std::thread::available_parallelism().map_or(1, |count| count.get().min(2));
    let method = if maximum {
        let dictionary = total_size.clamp(4096, 32 << 20).next_power_of_two() as u32;
        let mut options = Lzma2Options::from_level(9);
        options.set_dictionary_size(dictionary);
        options.set_nice_len(273);
        options.into()
    } else if related {
        // Keep one continuous history across adjacent revisions so matches can span whole ROMs.
        let dictionary = largest_file.saturating_add(64 * 1024).min(total_size)
            .clamp(4096, 16 << 20).next_power_of_two() as u32;
        let mut options = Lzma2Options::from_level(1);
        options.set_dictionary_size(dictionary);
        options.into()
    } else {
        let mut options = FastLzma2Options::new(4, threads as u32);
        options.dictionary_override = Some(total_size.clamp(4096, 4 << 20).next_power_of_two() as u32);
        options.into()
    };
    writer.set_content_methods(vec![method]);
    writer.push_archive_entries(entries, sources).map_err(io::Error::other)?;
    writer.finish().map_err(io::Error::other)?;
    Ok(())
}
