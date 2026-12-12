//! ISO 9660 CD/DVD images, with Joliet and Rock Ridge long names.
use super::*;

const SECTOR: u64 = 2048;

struct Rec {
    name: String,
    lba: u32,
    len: u32,
    dir: bool,
    more: bool,
    mtime: Option<i64>,
}

fn rec_time(b: &[u8]) -> Option<i64> {
    if b[1] == 0 {
        return None;
    }
    let off = (b[6] as i8) as i64 * 15 * 60;
    Some(crate::archive::unix_from_civil(1900 + b[0] as i64, b[1] as i64, b[2] as i64, b[3] as i64, b[4] as i64, b[5] as i64) - off)
}

/// Rock Ridge "NM" alternate name from the system use area.
fn rr_name(su: &[u8]) -> Option<String> {
    let mut i = 0;
    let mut out = String::new();
    let mut found = false;
    while i + 4 <= su.len() {
        let len = su[i + 2] as usize;
        if len < 4 || i + len > su.len() {
            break;
        }
        if &su[i..i + 2] == b"NM" && len >= 5 {
            let flags = su[i + 4];
            if flags & 0x06 == 0 {
                out.push_str(&String::from_utf8_lossy(&su[i + 5..i + len]));
                found = true;
            }
        }
        i += len;
    }
    found.then_some(out)
}

fn parse_dir(b: &[u8], joliet: bool, rock: bool) -> Vec<Rec> {
    let mut v = vec![];
    let mut i = 0usize;
    while i < b.len() {
        let len = b[i] as usize;
        if len == 0 {
            // records never cross sectors: jump to the next one
            i = (i / SECTOR as usize + 1) * SECTOR as usize;
            continue;
        }
        if len < 34 || i + len > b.len() {
            break;
        }
        let r = &b[i..i + len];
        let nl = r[32] as usize;
        let raw = &r[33..(33 + nl).min(len)];
        if !(nl == 1 && (raw[0] == 0 || raw[0] == 1)) {
            let flags = r[25];
            let mut name = if joliet {
                let u: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
                String::from_utf16_lossy(&u)
            } else {
                String::from_utf8_lossy(raw).to_string()
            };
            if rock {
                let su_start = 33 + nl + (1 - nl % 2);
                if su_start < len {
                    if let Some(n) = rr_name(&r[su_start..]) {
                        name = n;
                    }
                }
            }
            if !rock || !name.contains('/') {
                if let Some(k) = name.find(';') {
                    name.truncate(k);
                }
                if !joliet && !rock {
                    if name.ends_with('.') {
                        name.pop();
                    }
                }
            }
            v.push(Rec { name, lba: le32(r, 2), len: le32(r, 10), dir: flags & 2 != 0, more: flags & 0x80 != 0, mtime: rec_time(&r[18..25]) });
        }
        i += len;
    }
    v
}

pub fn walk<R: Read + Seek>(f: &mut R, want: &dyn Fn(&Entry) -> bool, visit: &mut Visit) -> Res<()> {
    let mut pvd_root: Option<Vec<u8>> = None;
    let mut joliet_root: Option<Vec<u8>> = None;
    for s in 16..64u64 {
        let vd = read_at(f, s * SECTOR, 2048)?;
        if &vd[1..6] != b"CD001" {
            break;
        }
        match vd[0] {
            1 if pvd_root.is_none() => pvd_root = Some(vd[156..190].to_vec()),
            2 if &vd[88..90] == b"%/" && matches!(vd[90], b'@' | b'C' | b'E') => joliet_root = Some(vd[156..190].to_vec()),
            255 => break,
            _ => {}
        }
    }
    let pvd_root = pvd_root.ok_or_else(|| bad("not an ISO 9660 image (UDF-only images are not supported)"))?;
    // Rock Ridge? look for "SP" / "RR" / "NM" in the root's "." entry
    let root_lba = le32(&pvd_root, 2) as u64;
    let first = read_at(f, root_lba * SECTOR, 2048)?;
    let dot_len = first[0] as usize;
    let rock = dot_len > 34 && first[34..dot_len].windows(2).any(|w| w == b"SP" || w == b"RR" || w == b"NM");
    let (root, joliet, rock) = match (&joliet_root, rock) {
        (_, true) => (pvd_root, false, true),
        (Some(j), false) => (j.clone(), true, false),
        (None, false) => (pvd_root, false, false),
    };
    let mut stack = vec![(String::new(), le32(&root, 2), le32(&root, 10))];
    let mut seen = std::collections::HashSet::new();
    while let Some((prefix, lba, len)) = stack.pop() {
        if !seen.insert(lba) || len > 64 << 20 {
            continue;
        }
        let b = read_at(f, lba as u64 * SECTOR, len as usize)?;
        let recs = parse_dir(&b, joliet, rock);
        let mut i = 0;
        while i < recs.len() {
            let r = &recs[i];
            let path = join(&prefix, &r.name);
            if r.dir {
                visit(&dir_entry(path.clone(), r.mtime), None)?;
                stack.push((path, r.lba, r.len));
                i += 1;
                continue;
            }
            // multi-extent files: consecutive records with the "more" flag
            let mut extents = vec![(r.lba, r.len)];
            let mut j = i;
            while recs[j].more && j + 1 < recs.len() {
                j += 1;
                extents.push((recs[j].lba, recs[j].len));
            }
            let size: u64 = extents.iter().map(|e| e.1 as u64).sum();
            let e = file_entry(path, size, None, r.mtime);
            emit(&e, want, visit, || Ok(Box::new(Extents { f: &mut *f, ext: extents.clone(), k: 0, pos: 0 }) as Box<dyn Read + '_>))?;
            i = j + 1;
        }
    }
    Ok(())
}

struct Extents<'a, R> {
    f: &'a mut R,
    ext: Vec<(u32, u32)>,
    k: usize,
    pos: u64,
}

impl<R: Read + Seek> Read for Extents<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while self.k < self.ext.len() {
            let (lba, len) = self.ext[self.k];
            if self.pos >= len as u64 {
                self.k += 1;
                self.pos = 0;
                continue;
            }
            let n = (buf.len() as u64).min(len as u64 - self.pos) as usize;
            self.f.seek(SeekFrom::Start(lba as u64 * SECTOR + self.pos))?;
            let k = self.f.read(&mut buf[..n])?;
            if k == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            self.pos += k as u64;
            return Ok(k);
        }
        Ok(0)
    }
}
