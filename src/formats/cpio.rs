//! cpio archives: "newc" (070701/070702), portable ASCII (070707) and old binary.
use super::*;

fn hex(b: &[u8]) -> Res<u64> {
    u64::from_str_radix(std::str::from_utf8(b).map_err(|_| bad("bad cpio header"))?, 16).map_err(|_| bad("bad cpio header"))
}
fn oct(b: &[u8]) -> Res<u64> {
    u64::from_str_radix(std::str::from_utf8(b).map_err(|_| bad("bad cpio header"))?.trim(), 8).map_err(|_| bad("bad cpio header"))
}

fn skip(r: &mut dyn Read, n: u64) -> Res<()> {
    io::copy(&mut r.take(n), &mut io::sink())?;
    Ok(())
}

/// Walk a cpio stream; `prefix` is prepended to every path.
pub fn walk(r: &mut dyn Read, prefix: &str, want: &dyn Fn(&Entry) -> bool, visit: &mut Visit) -> Res<()> {
    let mut pos: u64 = 0;
    loop {
        let mut magic = [0u8; 6];
        if read_full(r, &mut magic)? < 6 {
            return Ok(());
        }
        pos += 6;
        let (mode, mtime, size, name_len, align): (u64, u64, u64, u64, u64);
        if &magic == b"070701" || &magic == b"070702" {
            let mut h = [0u8; 104];
            if read_full(r, &mut h)? != 104 {
                return Err(bad("truncated cpio header"));
            }
            pos += 104;
            mode = hex(&h[8..16])?;
            mtime = hex(&h[40..48])?;
            size = hex(&h[48..56])?;
            name_len = hex(&h[88..96])?;
            align = 4;
        } else if &magic == b"070707" {
            let mut h = [0u8; 70];
            if read_full(r, &mut h)? != 70 {
                return Err(bad("truncated cpio header"));
            }
            pos += 70;
            mode = oct(&h[12..18])?;
            mtime = oct(&h[42..53])?;
            name_len = oct(&h[53..59])?;
            size = oct(&h[59..70])?;
            align = 1;
        } else if magic[0..2] == [0xC7, 0x71] || magic[0..2] == [0x71, 0xC7] {
            let be = magic[0] == 0x71;
            let mut rest = [0u8; 20];
            if read_full(r, &mut rest)? != 20 {
                return Err(bad("truncated cpio header"));
            }
            pos += 20;
            let mut h = magic.to_vec();
            h.extend_from_slice(&rest);
            let w = |o: usize| -> u64 { if be { u16::from_be_bytes([h[o], h[o + 1]]) as u64 } else { u16::from_le_bytes([h[o], h[o + 1]]) as u64 } };
            mode = w(6);
            mtime = (w(16) << 16) | w(18);
            name_len = w(20);
            size = (w(22) << 16) | w(24);
            align = 2;
        } else {
            return Err(bad("not a cpio archive"));
        }
        let mut name = vec![0u8; name_len as usize];
        if read_full(r, &mut name)? != name.len() {
            return Err(bad("truncated cpio name"));
        }
        pos += name_len;
        let pad = (align - pos % align) % align;
        skip(r, pad)?;
        pos += pad;
        let name = String::from_utf8_lossy(&name).trim_end_matches('\0').to_string();
        if name == "TRAILER!!!" {
            return Ok(());
        }
        let path = crate::archive::clean_path(&join(prefix, &name));
        let kind = mode & 0o170000;
        if !path.is_empty() {
            if kind == 0o040000 {
                visit(&dir_entry(path, Some(mtime as i64)), None)?;
            } else if kind == 0o100000 || kind == 0 {
                let e = file_entry(path, size, None, Some(mtime as i64));
                if want(&e) {
                    let mut t = (&mut *r).take(size);
                    visit(&e, Some(&mut t))?;
                    io::copy(&mut t, &mut io::sink())?;
                } else {
                    visit(&e, None)?;
                    skip(r, size)?;
                }
                pos += size;
                let pad = (align - pos % align) % align;
                skip(r, pad)?;
                pos += pad;
                continue;
            }
        }
        skip(r, size)?;
        pos += size;
        let pad = (align - pos % align) % align;
        skip(r, pad)?;
        pos += pad;
    }
}
