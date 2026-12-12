//! LHA / LZH archives (delharc).
use super::*;

pub fn walk(path: &Path, want: &dyn Fn(&Entry) -> bool, visit: &mut Visit) -> Res<()> {
    let src = BufReader::new(open(path)?);
    let mut r = delharc::LhaDecodeReader::new(src).map_err(|e| bad(format!("LZH: {}", e)))?;
    loop {
        let h = r.header();
        let name = crate::archive::clean_path(&h.parse_pathname_to_str());
        let mtime = if h.level < 2 { dos_time(h.last_modified) } else { Some(h.last_modified as i64) };
        if h.is_directory() {
            visit(&dir_entry(name, mtime), None)?;
        } else {
            let e = file_entry(name, h.original_size, Some(h.compressed_size), mtime);
            if want(&e) {
                if !r.is_decoder_supported() {
                    return Err(bad(format!("{}: unsupported LZH method {}", e.path, String::from_utf8_lossy(&r.header().compression))));
                }
                visit(&e, Some(&mut r))?;
                r.crc_check().map_err(|_| bad(format!("{}: CRC error", e.path)))?;
            } else {
                visit(&e, None)?;
            }
        }
        match r.seek_next_file() {
            Ok(true) => {}
            Ok(false) => return Ok(()),
            Err(e) => return Err(bad(format!("LZH: {}", e))),
        }
    }
}
