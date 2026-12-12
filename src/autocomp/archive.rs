use std::{
    fs::File,
    io::{self, BufReader, Read, Seek, Write},
    path::Path,
};

use zip::{write::SimpleFileOptions, CompressionMethod, ZipArchive, ZipWriter};

use super::{invalid, PassProgress};

pub fn zip(input: &Path, output: &mut (impl Write + Seek), level: Option<i64>, progress: &mut PassProgress<'_>) -> io::Result<()> {
    let mut writer = ZipWriter::new(output);
    let mut source = BufReader::with_capacity(128 * 1024, File::open(input)?);
    let opts = SimpleFileOptions::default()
        .compression_method(if level.is_some() { CompressionMethod::Deflated } else { CompressionMethod::Stored })
        .compression_level(level);
    if input.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("zip")) {
        let mut archive = ZipArchive::new(source).map_err(io::Error::other)?;
        if progress.report.is_some() {
            let mut total = 0u64;
            for index in 0..archive.len() {
                let entry = archive.by_index_raw(index).map_err(io::Error::other)?;
                if !entry.is_dir() {
                    total = total.checked_add(entry.size()).ok_or_else(|| invalid("ZIP is too large."))?;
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
                writer.add_directory(name, SimpleFileOptions::default()).map_err(io::Error::other)?;
            } else {
                writer.start_file(name, opts.large_file(entry.size() >= u32::MAX as u64))
                    .map_err(io::Error::other)?;
                copy(&mut entry, &mut writer, progress)?;
            }
        }
    } else {
        let size = source.get_ref().metadata()?.len();
        progress.begin(size);
        let name = input.file_name().and_then(|name| name.to_str())
            .ok_or_else(|| invalid("Filename is not UTF-8."))?;
        writer.start_file(name, opts.large_file(size >= u32::MAX as u64))
            .map_err(io::Error::other)?;
        copy(&mut source, &mut writer, progress)?;
    }
    writer.finish().map_err(io::Error::other)?;
    Ok(())
}

fn copy(source: &mut impl Read, output: &mut impl Write, progress: &mut PassProgress<'_>) -> io::Result<()> {
    let mut buffer = [0; 64 * 1024];
    loop {
        progress.check()?;
        let size = match source.read(&mut buffer) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            result => result?,
        };
        if size == 0 { return Ok(()); }
        output.write_all(&buffer[..size])?;
        progress.advance(size);
    }
}
