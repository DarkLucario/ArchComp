//! Microsoft Compiled HTML Help (.chm): ITSF container with an LZX-compressed section.
use super::*;

fn encint(b: &[u8], i: &mut usize) -> Option<u64> {
    let mut v: u64 = 0;
    loop {
        let c = *b.get(*i)?;
        *i += 1;
        v = (v << 7) | (c & 0x7F) as u64;
        if c & 0x80 == 0 {
            return Some(v);
        }
    }
}

struct Item {
    name: String,
    section: u64,
    off: u64,
    len: u64,
}

fn window(bytes: u32) -> lzxd::WindowSize {
    use lzxd::WindowSize::*;
    match bytes {
        0..=0x8000 => KB32,
        0x8001..=0x10000 => KB64,
        0x10001..=0x20000 => KB128,
        0x20001..=0x40000 => KB256,
        0x40001..=0x80000 => KB512,
        0x80001..=0x100000 => MB1,
        _ => MB2,
    }
}

pub fn walk<R: Read + Seek>(f: &mut R, want: &dyn Fn(&Entry) -> bool, visit: &mut Visit) -> Res<()> {
    let h = read_at(f, 0, 0x60)?;
    if &h[0..4] != b"ITSF" {
        return Err(bad("not a CHM file"));
    }
    let version = le32(&h, 4);
    let dir_off = le64(&h, 0x48);
    let dir_len = le64(&h, 0x50);
    let content = if version >= 3 { le64(&h, 0x58) } else { dir_off + dir_len };
    let itsp = read_at(f, dir_off, 0x54)?;
    if &itsp[0..4] != b"ITSP" {
        return Err(bad("CHM: bad directory"));
    }
    let hdr_len = le32(&itsp, 8) as u64;
    let chunk = le32(&itsp, 16) as u64;
    let nchunks = le32(&itsp, 44) as u64;
    let mut items = vec![];
    for c in 0..nchunks {
        let b = read_at(f, dir_off + hdr_len + c * chunk, chunk as usize)?;
        if &b[0..4] != b"PMGL" {
            continue;
        }
        let end = (chunk - le32(&b, 4) as u64) as usize;
        let mut i = 20;
        while i < end {
            let Some(nl) = encint(&b, &mut i) else { break };
            let nl = nl as usize;
            if i + nl > b.len() {
                break;
            }
            let name = String::from_utf8_lossy(&b[i..i + nl]).to_string();
            i += nl;
            let (Some(section), Some(off), Some(len)) = (encint(&b, &mut i), encint(&b, &mut i), encint(&b, &mut i)) else { break };
            items.push(Item { name, section, off, len });
        }
    }
    let find = |n: &str| items.iter().find(|it| it.name.eq_ignore_ascii_case(n));
    let mut sec1: Option<Vec<u8>> = None;
    let mut load_sec1 = |f: &mut R| -> Res<Vec<u8>> {
        let ctl = find("::DataSpace/Storage/MSCompressed/ControlData").ok_or_else(|| bad("CHM: no LZX control data"))?;
        let rt = find("::DataSpace/Storage/MSCompressed/Transform/{7FC28940-9D31-11D0-9B27-00A0C91E9C7C}/InstanceData/ResetTable").ok_or_else(|| bad("CHM: no reset table"))?;
        let ct = find("::DataSpace/Storage/MSCompressed/Content").ok_or_else(|| bad("CHM: no content"))?;
        let c = read_at(f, content + ctl.off, ctl.len as usize)?;
        if c.len() < 24 || &c[4..8] != b"LZXC" {
            return Err(bad("CHM: bad control data"));
        }
        let ver = le32(&c, 8);
        let (mut reset, mut win) = (le32(&c, 12), le32(&c, 16));
        let per = le32(&c, 20).max(1);
        if ver == 2 {
            reset *= 0x8000;
            win *= 0x8000;
        }
        let t = read_at(f, content + rt.off, rt.len as usize)?;
        let blocks = le32(&t, 4) as usize;
        let tab = le32(&t, 12) as usize;
        let ulen = le64(&t, 16);
        let block_len = le64(&t, 32).max(1);
        let offs: Vec<u64> = (0..blocks).map(|k| le64(&t, tab + 8 * k)).collect();
        let data = read_at(f, content + ct.off, ct.len as usize)?;
        let reset_blocks = ((reset as u64 / (win as u64 / 2).max(1)) * per as u64).max(1);
        let mut out = Vec::with_capacity(ulen as usize);
        let mut dec = lzxd::Lzxd::new(window(win));
        for k in 0..blocks {
            if k as u64 % reset_blocks == 0 && k > 0 {
                dec = lzxd::Lzxd::new(window(win));
            }
            let s = offs[k] as usize;
            let e = if k + 1 < blocks { offs[k + 1] as usize } else { data.len() };
            let want_len = (ulen - out.len() as u64).min(block_len) as usize;
            let part = dec.decompress_next(&data[s.min(data.len())..e.min(data.len())], want_len).map_err(|e| bad(format!("CHM LZX: {e}")))?;
            out.extend_from_slice(part);
        }
        Ok(out)
    };
    for it in &items {
        if !it.name.starts_with('/') || it.name.starts_with("/#") || it.name.starts_with("/$") || it.name == "/" {
            continue;
        }
        let path = crate::archive::clean_path(&it.name);
        if it.name.ends_with('/') {
            visit(&dir_entry(path, None), None)?;
            continue;
        }
        let e = file_entry(path, it.len, None, None);
        if !want(&e) {
            visit(&e, None)?;
            continue;
        }
        if it.section == 0 {
            let mut r = Sub::new(&mut *f, content + it.off, it.len);
            visit(&e, Some(&mut r))?;
        } else {
            if sec1.is_none() {
                sec1 = Some(load_sec1(f)?);
            }
            let d = sec1.as_ref().unwrap();
            let s = (it.off as usize).min(d.len());
            let en = (it.off + it.len).min(d.len() as u64) as usize;
            visit(&e, Some(&mut &d[s..en]))?;
        }
    }
    Ok(())
}
