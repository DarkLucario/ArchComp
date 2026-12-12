//! Windows Imaging (WIM) files: uncompressed, XPRESS and LZX resources.
//! Each image becomes a top-level folder.
use super::*;
use std::collections::HashMap;

const RES_COMPRESSED: u8 = 0x04;
const RES_SOLID: u8 = 0x10 | 0x20;

#[derive(Clone, Copy, Debug)]
struct ResHdr {
    size: u64,
    flags: u8,
    offset: u64,
    orig: u64,
}

fn reshdr(b: &[u8], o: usize) -> ResHdr {
    let x = le64(b, o);
    ResHdr { size: x & 0x00FF_FFFF_FFFF_FFFF, flags: (x >> 56) as u8, offset: le64(b, o + 8), orig: le64(b, o + 16) }
}

#[derive(Clone, Copy)]
enum Comp {
    None,
    Xpress,
    Lzx,
    Lzms,
}

struct Wim {
    comp: Comp,
    chunk: usize,
}

impl Wim {
    /// Read a whole resource into memory (metadata) or stream it chunk by chunk (file data).
    fn read_resource<R: Read + Seek>(&self, f: &mut R, h: ResHdr, mut sink: impl FnMut(&[u8]) -> Res<()>) -> Res<()> {
        if h.flags & RES_SOLID != 0 {
            return Err(bad("This WIM uses solid (LZMS / ESD) resources, which are not supported"));
        }
        if h.flags & RES_COMPRESSED == 0 || matches!(self.comp, Comp::None) {
            let mut sub = Sub::new(&mut *f, h.offset, h.orig.min(h.size));
            let mut buf = vec![0u8; 1 << 16];
            loop {
                let n = sub.read(&mut buf)?;
                if n == 0 {
                    return Ok(());
                }
                sink(&buf[..n])?;
            }
        }
        if matches!(self.comp, Comp::Lzms) {
            return Err(bad("LZMS-compressed WIM files are not supported"));
        }
        let cs = self.chunk as u64;
        let nchunks = h.orig.div_ceil(cs);
        let ent = if h.orig > u32::MAX as u64 { 8 } else { 4 };
        let tab_len = (nchunks.saturating_sub(1)) * ent;
        let tab = read_at(f, h.offset, tab_len as usize)?;
        let data0 = h.offset + tab_len;
        let comp_total = h.size - tab_len;
        let off = |i: u64| -> u64 {
            if i == 0 {
                0
            } else if ent == 8 {
                le64(&tab, ((i - 1) * 8) as usize)
            } else {
                le32(&tab, ((i - 1) * 4) as usize) as u64
            }
        };
        for i in 0..nchunks {
            let start = off(i);
            let end = if i + 1 < nchunks { off(i + 1) } else { comp_total };
            let out_len = if i + 1 < nchunks { cs } else { h.orig - cs * (nchunks - 1) } as usize;
            let raw = read_at(f, data0 + start, (end - start) as usize)?;
            if raw.len() == out_len {
                sink(&raw)?;
                continue;
            }
            let dec = match self.comp {
                Comp::Xpress => super::xpress::decompress(&raw, out_len)?,
                Comp::Lzx => super::lzx::decompress_wim(&raw, out_len)?,
                _ => unreachable!(),
            };
            sink(&dec)?;
        }
        Ok(())
    }

    fn read_all<R: Read + Seek>(&self, f: &mut R, h: ResHdr) -> Res<Vec<u8>> {
        let mut v = Vec::with_capacity(h.orig as usize);
        self.read_resource(f, h, |b| {
            v.extend_from_slice(b);
            Ok(())
        })?;
        Ok(v)
    }
}

/// Streams a resource through `Read` (decompressing chunk by chunk on demand).
struct ResReader<'a, R> {
    wim: &'a Wim,
    f: &'a mut R,
    h: ResHdr,
    chunk_i: u64,
    buf: Vec<u8>,
    pos: usize,
}

impl<R: Read + Seek> Read for ResReader<'_, R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.buf.len() {
            // decode the next chunk by reading the whole resource range for that chunk
            let total_chunks = if self.h.flags & RES_COMPRESSED != 0 && !matches!(self.wim.comp, Comp::None) { self.h.orig.div_ceil(self.wim.chunk as u64) } else { self.h.orig.div_ceil(1 << 16) };
            if self.chunk_i >= total_chunks {
                return Ok(0);
            }
            self.buf = self.chunk(self.chunk_i).map_err(|e| io::Error::other(e.to_string()))?;
            self.pos = 0;
            self.chunk_i += 1;
        }
        let n = out.len().min(self.buf.len() - self.pos);
        out[..n].copy_from_slice(&self.buf[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

impl<R: Read + Seek> ResReader<'_, R> {
    fn chunk(&mut self, i: u64) -> Res<Vec<u8>> {
        let h = self.h;
        if h.flags & RES_SOLID != 0 {
            return Err(bad("This WIM uses solid (LZMS / ESD) resources, which are not supported"));
        }
        if h.flags & RES_COMPRESSED == 0 || matches!(self.wim.comp, Comp::None) {
            let start = i << 16;
            let n = (h.orig - start).min(1 << 16) as usize;
            return read_at(self.f, h.offset + start, n);
        }
        if matches!(self.wim.comp, Comp::Lzms) {
            return Err(bad("LZMS-compressed WIM files are not supported"));
        }
        let cs = self.wim.chunk as u64;
        let nchunks = h.orig.div_ceil(cs);
        let ent = if h.orig > u32::MAX as u64 { 8u64 } else { 4 };
        let tab_len = nchunks.saturating_sub(1) * ent;
        let entry = |k: u64, f: &mut R| -> Res<u64> {
            if k == 0 {
                return Ok(0);
            }
            let b = read_at(f, h.offset + (k - 1) * ent, ent as usize)?;
            Ok(if ent == 8 { le64(&b, 0) } else { le32(&b, 0) as u64 })
        };
        let start = entry(i, self.f)?;
        let end = if i + 1 < nchunks { entry(i + 1, self.f)? } else { h.size - tab_len };
        let out_len = if i + 1 < nchunks { cs } else { h.orig - cs * (nchunks - 1) } as usize;
        let raw = read_at(self.f, h.offset + tab_len + start, (end - start) as usize)?;
        if raw.len() == out_len {
            return Ok(raw);
        }
        match self.wim.comp {
            Comp::Xpress => super::xpress::decompress(&raw, out_len),
            Comp::Lzx => super::lzx::decompress_wim(&raw, out_len),
            _ => unreachable!(),
        }
    }
}

struct Dentry {
    name: String,
    dir: bool,
    subdir: u64,
    mtime: Option<i64>,
    hash: [u8; 20],
}

fn parse_dentry(m: &[u8], o: usize) -> Option<(Dentry, usize)> {
    if o + 8 > m.len() {
        return None;
    }
    let len = le64(m, o) as usize;
    if len < 102 || o + len > m.len() {
        return None;
    }
    let attrs = le32(m, o + 8);
    let subdir = le64(m, o + 16);
    let mtime = filetime(le64(m, o + 56));
    let mut hash = [0u8; 20];
    hash.copy_from_slice(&m[o + 64..o + 84]);
    let nstreams = le16(m, o + 96) as usize;
    let name_n = le16(m, o + 100) as usize;
    let name = utf16le(&m[o + 102..(o + 102 + name_n).min(m.len())]);
    // alternate data streams follow the dentry; an unnamed one carries the file data
    let mut next = o + ((len + 7) & !7);
    for _ in 0..nstreams {
        if next + 38 > m.len() {
            break;
        }
        let slen = le64(m, next) as usize;
        let sname_n = le16(m, next + 36);
        if sname_n == 0 && hash.iter().all(|&x| x == 0) {
            hash.copy_from_slice(&m[next + 16..next + 36]);
        }
        if slen == 0 {
            break;
        }
        next += (slen + 7) & !7;
    }
    Some((Dentry { name, dir: attrs & 0x10 != 0, subdir, mtime, hash }, next))
}

pub fn walk<R: Read + Seek>(f: &mut R, want: &dyn Fn(&Entry) -> bool, visit: &mut Visit) -> Res<()> {
    let h = read_at(f, 0, 208)?;
    if &h[0..8] != b"MSWIM\0\0\0" {
        return Err(bad("not a WIM file"));
    }
    let flags = le32(&h, 16);
    let comp = if flags & 0x2 == 0 {
        Comp::None
    } else if flags & 0x20000 != 0 {
        Comp::Xpress
    } else if flags & 0x40000 != 0 {
        Comp::Lzx
    } else if flags & 0x80000 != 0 {
        Comp::Lzms
    } else {
        Comp::None
    };
    let chunk = match le32(&h, 20) {
        0 => 32768,
        c => c as usize,
    };
    let part = le16(&h, 40);
    let images = le32(&h, 44);
    let wim = Wim { comp, chunk };
    let lookup_h = reshdr(&h, 48);
    let table = wim.read_all(f, lookup_h)?;
    let mut by_hash: HashMap<[u8; 20], ResHdr> = HashMap::new();
    let mut metas = vec![];
    for e in table.chunks_exact(50) {
        let r = reshdr(e, 0);
        let p = le16(e, 24);
        let mut hash = [0u8; 20];
        hash.copy_from_slice(&e[30..50]);
        if r.flags & 0x02 != 0 {
            metas.push(r);
        } else if p == part {
            by_hash.insert(hash, r);
        }
    }
    for (k, mh) in metas.iter().enumerate() {
        let meta = wim.read_all(f, *mh)?;
        if meta.len() < 8 {
            continue;
        }
        let sec_len = le32(&meta, 0) as usize;
        let root_off = if sec_len == 0 { 8 } else { (sec_len + 7) & !7 };
        let top = if images > 1 || metas.len() > 1 { format!("{}", k + 1) } else { String::new() };
        if !top.is_empty() {
            visit(&dir_entry(top.clone(), None), None)?;
        }
        let Some((root, _)) = parse_dentry(&meta, root_off) else { continue };
        let mut stack = vec![(top, root.subdir as usize)];
        let mut guard = 0;
        while let Some((prefix, mut off)) = stack.pop() {
            guard += 1;
            if off == 0 || guard > 2_000_000 {
                continue;
            }
            while let Some((d, next)) = parse_dentry(&meta, off) {
                let path = join(&prefix, &d.name);
                if d.dir {
                    visit(&dir_entry(path.clone(), d.mtime), None)?;
                    stack.push((path, d.subdir as usize));
                } else {
                    let res = by_hash.get(&d.hash).copied();
                    let size = res.map(|r| r.orig).unwrap_or(0);
                    let e = file_entry(path, size, res.map(|r| r.size), d.mtime);
                    match res {
                        Some(r) if want(&e) => {
                            let mut rr = ResReader { wim: &wim, f: &mut *f, h: r, chunk_i: 0, buf: vec![], pos: 0 };
                            visit(&e, Some(&mut rr))?;
                        }
                        None if want(&e) => visit(&e, Some(&mut io::empty()))?,
                        _ => visit(&e, None)?,
                    }
                }
                off = next;
            }
        }
    }
    Ok(())
}
