//! EGG archives (ESTsoft ALZip): stored / deflate / bzip2 / LZMA entries.
//! AZO compression and AES encryption are not supported.
use super::*;

const SIG_END: u32 = 0x08E2_8222;
const SIG_FILE: u32 = 0x0A85_90E3;
const SIG_BLOCK: u32 = 0x02B5_0C13;
const SIG_NAME: u32 = 0x0A85_91AC;
const SIG_WININFO: u32 = 0x2C86_950B;
const SIG_POSIX: u32 = 0x1EE9_22E5;
const SIG_ENCRYPT: u32 = 0x08D1_470F;
const SIG_COMMENT: u32 = 0x04C6_3672;
const SIG_SPLIT: u32 = 0x2464_4FA0;
const SIG_SOLID: u32 = 0x2463_5030;

struct File {
    name: String,
    mtime: Option<i64>,
    dir: bool,
    size: u64,
    enc: bool,
    blocks: Vec<(u8, u64, u64, u64)>, // method, data offset, packed, unpacked
}

/// Skip an "extra field": bit flag u8, size u16 or u32.
fn extra<R: Read + Seek>(f: &mut R, pos: &mut u64) -> Res<Vec<u8>> {
    let fl = read_at(f, *pos, 1)?[0];
    *pos += 1;
    let size = if fl & 1 != 0 {
        let b = read_at(f, *pos, 4)?;
        *pos += 4;
        le32(&b, 0) as usize
    } else {
        let b = read_at(f, *pos, 2)?;
        *pos += 2;
        le16(&b, 0) as usize
    };
    let mut v = vec![fl];
    v.extend(read_at(f, *pos, size)?);
    *pos += size as u64;
    Ok(v)
}

pub fn walk<R: Read + Seek>(f: &mut R, _pwd: &str, want: &dyn Fn(&Entry) -> bool, visit: &mut Visit) -> Res<()> {
    let h = read_at(f, 0, 14)?;
    if &h[0..4] != b"EGGA" {
        return Err(bad("not an EGG archive"));
    }
    let mut pos = 14u64;
    // archive header extras until END
    loop {
        let s = le32(&read_at(f, pos, 4)?, 0);
        pos += 4;
        match s {
            SIG_END => break,
            SIG_SPLIT => return Err(bad("Split EGG archives are not supported")),
            SIG_SOLID => {
                extra(f, &mut pos)?;
            }
            _ => {
                extra(f, &mut pos)?;
            }
        }
    }
    let mut files: Vec<File> = vec![];
    let total = f.seek(SeekFrom::End(0))?;
    while pos + 4 <= total {
        let s = le32(&read_at(f, pos, 4)?, 0);
        pos += 4;
        match s {
            SIG_FILE => {
                let b = read_at(f, pos, 12)?;
                pos += 12;
                let mut file = File { name: String::new(), mtime: None, dir: false, size: le64(&b, 4), enc: false, blocks: vec![] };
                loop {
                    let s2 = le32(&read_at(f, pos, 4)?, 0);
                    pos += 4;
                    match s2 {
                        SIG_END => break,
                        SIG_NAME => {
                            let x = extra(f, &mut pos)?;
                            let fl = x[0];
                            let mut o = 1;
                            if fl & 0x08 != 0 {
                                o += 2; // locale
                            }
                            if fl & 0x10 != 0 {
                                o += 4; // parent path id
                            }
                            let raw = &x[o.min(x.len())..];
                            file.name = if fl & 0x08 != 0 { encoding_rs::EUC_KR.decode(raw).0.into_owned() } else { String::from_utf8_lossy(raw).to_string() };
                        }
                        SIG_WININFO => {
                            let x = extra(f, &mut pos)?;
                            if x.len() >= 10 {
                                file.mtime = filetime(le64(&x, 1));
                                file.dir = x[9] & 0x80 != 0;
                            }
                        }
                        SIG_POSIX => {
                            let x = extra(f, &mut pos)?;
                            if x.len() >= 5 {
                                file.dir = le32(&x, 1) & 0o170000 == 0o040000;
                            }
                        }
                        SIG_ENCRYPT => {
                            extra(f, &mut pos)?;
                            file.enc = true;
                        }
                        _ => {
                            extra(f, &mut pos)?;
                        }
                    }
                }
                files.push(file);
            }
            SIG_BLOCK => {
                let b = read_at(f, pos, 14)?;
                pos += 14;
                let method = b[0];
                let unpacked = le32(&b, 2) as u64;
                let packed = le32(&b, 6) as u64;
                // END signature follows
                pos += 4;
                if let Some(last) = files.last_mut() {
                    last.blocks.push((method, pos, packed, unpacked));
                }
                pos += packed;
            }
            SIG_COMMENT => {
                extra(f, &mut pos)?;
            }
            SIG_END => {}
            _ => break,
        }
    }
    for file in files {
        let name = crate::archive::clean_path(&file.name.replace('\\', "/"));
        if name.is_empty() {
            continue;
        }
        if file.dir {
            visit(&dir_entry(name, file.mtime), None)?;
            continue;
        }
        let mut e = file_entry(name, file.size, Some(file.blocks.iter().map(|b| b.2).sum()), file.mtime);
        e.encrypted = file.enc;
        if !want(&e) {
            visit(&e, None)?;
            continue;
        }
        if file.enc {
            return Err(bad("Encrypted EGG archives are not supported"));
        }
        let mut out = Vec::with_capacity(file.size as usize);
        for (method, off, packed, unpacked) in &file.blocks {
            let data = read_at(f, *off, *packed as usize)?;
            match method {
                0 => out.extend_from_slice(&data),
                1 => {
                    flate2::read::DeflateDecoder::new(&data[..]).take(*unpacked).read_to_end(&mut out)?;
                }
                2 => {
                    bzip2::read::BzDecoder::new(&data[..]).take(*unpacked).read_to_end(&mut out)?;
                }
                4 => {
                    // 4-byte header (version, props size) then 5 property bytes, then raw LZMA
                    if data.len() < 9 {
                        return Err(bad("EGG: bad LZMA block"));
                    }
                    let props = data[4];
                    let dict = le32(&data, 5);
                    let r = lzma_rust2::LzmaReader::new_with_props(&data[9..], *unpacked, props, dict, None).map_err(|e| bad(e.to_string()))?;
                    r.take(*unpacked).read_to_end(&mut out)?;
                }
                3 => return Err(bad(format!("{}: AZO compression (EGG) is not supported", e.path))),
                m => return Err(bad(format!("{}: unsupported EGG method {m}", e.path))),
            }
        }
        visit(&e, Some(&mut &out[..]))?;
    }
    Ok(())
}
