//! Unix packaging formats: ar (and Debian .deb) and RPM.
use super::*;

pub fn walk_ar<R: Read + Seek>(f: &mut R, want: &dyn Fn(&Entry) -> bool, visit: &mut Visit) -> Res<()> {
    let mut magic = [0u8; 8];
    f.seek(SeekFrom::Start(0))?;
    if read_full(f, &mut magic)? != 8 || &magic != b"!<arch>\n" {
        return Err(bad("not an ar archive"));
    }
    let mut pos = 8u64;
    let mut longnames: Vec<u8> = vec![];
    loop {
        f.seek(SeekFrom::Start(pos))?;
        let mut h = [0u8; 60];
        if read_full(f, &mut h)? < 60 {
            return Ok(());
        }
        let field = |a: usize, b: usize| String::from_utf8_lossy(&h[a..b]).trim().to_string();
        let mut name = field(0, 16);
        let mtime = field(16, 28).parse::<i64>().ok();
        let mut size: u64 = field(48, 58).parse().map_err(|_| bad("bad ar header"))?;
        let mut data_off = pos + 60;
        if name == "//" {
            longnames = read_at(f, data_off, size as usize)?;
        } else if name == "/" || name == "/SYM64/" || name == "__.SYMDEF" || name == "__.SYMDEF SORTED" {
            // symbol table
        } else {
            if let Some(n) = name.strip_prefix("#1/") {
                // BSD: name follows the header
                let nl: usize = n.parse().map_err(|_| bad("bad ar name"))?;
                let raw = read_at(f, data_off, nl)?;
                name = String::from_utf8_lossy(&raw).trim_end_matches('\0').to_string();
                data_off += nl as u64;
                size -= nl as u64;
            } else if let Some(n) = name.strip_prefix('/') {
                // GNU: offset into the "//" table
                if let Ok(o) = n.parse::<usize>() {
                    let rest = &longnames[o.min(longnames.len())..];
                    let end = rest.iter().position(|&c| c == b'\n').unwrap_or(rest.len());
                    name = String::from_utf8_lossy(&rest[..end]).trim_end_matches('/').to_string();
                }
            } else {
                name = name.trim_end_matches('/').to_string();
            }
            let e = file_entry(crate::archive::clean_path(&name), size, None, mtime);
            emit(&e, want, visit, || Ok(Box::new(Sub::new(&mut *f, data_off, size)) as Box<dyn Read + '_>))?;
        }
        pos = pos + 60 + {
            let s: u64 = field(48, 58).parse().unwrap_or(0);
            s + s % 2
        };
    }
}

/// Decompress a stream by sniffing its magic bytes.
pub(crate) fn sniff_decoder<'a>(mut r: Box<dyn Read + 'a>) -> Res<Box<dyn Read + 'a>> {
    let mut head = [0u8; 6];
    let n = read_full(&mut r, &mut head)?;
    let r: Box<dyn Read + 'a> = Box::new(io::Cursor::new(head[..n].to_vec()).chain(r));
    let h = &head[..n];
    Ok(if h.starts_with(&[0x1F, 0x8B]) {
        Box::new(flate2::read::MultiGzDecoder::new(BufReader::new(r)))
    } else if h.starts_with(b"BZh") {
        Box::new(bzip2::read::MultiBzDecoder::new(BufReader::new(r)))
    } else if h.starts_with(&[0xFD, b'7', b'z', b'X', b'Z', 0]) {
        Box::new(lzma_rust2::XzReader::new(BufReader::new(r), true))
    } else if h.starts_with(&[0x28, 0xB5, 0x2F, 0xFD]) {
        Box::new(ruzstd::decoding::StreamingDecoder::new(BufReader::new(r)).map_err(|e| bad(e.to_string()))?)
    } else if h.starts_with(&[0x5D, 0, 0]) {
        Box::new(lzma_rust2::LzmaReader::new_mem_limit(BufReader::new(r), u32::MAX, None).map_err(|e| bad(e.to_string()))?)
    } else if h.starts_with(b"LZIP") {
        Box::new(lzma_rust2::LzipReader::new(BufReader::new(r)))
    } else if h.starts_with(&[0x1F, 0x9D]) {
        Box::new(super::lzw::ZReader::new(BufReader::new(r))?)
    } else {
        r
    })
}

/// RPM: lead, signature header, header, then a compressed cpio payload.
pub fn walk_rpm<R: Read + Seek>(f: &mut R, want: &dyn Fn(&Entry) -> bool, visit: &mut Visit) -> Res<()> {
    let lead = read_at(f, 0, 96)?;
    if lead[0..4] != [0xED, 0xAB, 0xEE, 0xDB] {
        return Err(bad("not an RPM package"));
    }
    let mut pos = 96u64;
    for k in 0..2 {
        let h = read_at(f, pos, 16)?;
        if h[0..3] != [0x8E, 0xAD, 0xE8] {
            return Err(bad("bad RPM header"));
        }
        let n = be32(&h, 8) as u64;
        let sz = be32(&h, 12) as u64;
        pos += 16 + n * 16 + sz;
        if k == 0 {
            pos = (pos + 7) & !7; // the signature header is padded to 8 bytes
        }
    }
    f.seek(SeekFrom::Start(pos))?;
    let payload = sniff_decoder(Box::new(BufReader::new(&mut *f)))?;
    let mut payload = payload;
    super::cpio::walk(&mut payload, "", want, visit)
}
