//! Apple disk images (UDIF .dmg): zlib / bzip2 / ADC / LZFSE / LZMA / raw chunks.
//! Each partition is shown; FAT partitions can be browsed, HFS+ ones with `hfs`.
use super::*;

pub fn is_dmg(path: &Path) -> bool {
    let Ok(mut f) = std::fs::File::open(path) else { return false };
    let Ok(len) = f.seek(SeekFrom::End(0)) else { return false };
    if len < 512 {
        return false;
    }
    read_at(&mut f, len - 512, 4).map(|b| &b == b"koly").unwrap_or(false)
}

fn b64(s: &str) -> Vec<u8> {
    let mut out = vec![];
    let mut acc = 0u32;
    let mut n = 0;
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => continue,
        } as u32;
        acc = (acc << 6) | v;
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((acc >> n) as u8);
        }
    }
    out
}

#[derive(Clone, Copy)]
struct Chunk {
    typ: u32,
    start: u64, // byte offset within the partition
    len: u64,   // bytes
    coff: u64,
    clen: u64,
}

pub(crate) struct Part<'a, R> {
    f: &'a mut R,
    chunks: Vec<Chunk>,
    pub len: u64,
    pos: u64,
    cache: Option<(usize, Vec<u8>)>,
}

impl<R: Read + Seek> Part<'_, R> {
    fn load(&mut self, k: usize) -> io::Result<()> {
        if self.cache.as_ref().map(|c| c.0 == k).unwrap_or(false) {
            return Ok(());
        }
        let c = self.chunks[k];
        let n = c.len as usize;
        let data = match c.typ {
            0 | 2 => vec![0u8; n],
            1 => {
                let mut v = read_at(self.f, c.coff, c.clen as usize).map_err(io::Error::other)?;
                v.resize(n, 0);
                v
            }
            0x8000_0004 => {
                let raw = read_at(self.f, c.coff, c.clen as usize).map_err(io::Error::other)?;
                super::adc::decompress(&raw, n).map_err(io::Error::other)?
            }
            0x8000_0005 | 0x8000_0006 | 0x8000_0008 => {
                let raw = read_at(self.f, c.coff, c.clen as usize).map_err(io::Error::other)?;
                let mut out = Vec::with_capacity(n);
                let r: Box<dyn Read> = match c.typ {
                    0x8000_0005 => Box::new(flate2::read::ZlibDecoder::new(io::Cursor::new(raw))),
                    0x8000_0006 => Box::new(bzip2::read::BzDecoder::new(io::Cursor::new(raw))),
                    _ => super::unix::sniff_decoder(Box::new(io::Cursor::new(raw))).map_err(io::Error::other)?,
                };
                r.take(n as u64).read_to_end(&mut out)?;
                out.resize(n, 0);
                out
            }
            0x8000_0007 => {
                let raw = read_at(self.f, c.coff, c.clen as usize).map_err(io::Error::other)?;
                let mut out = Vec::with_capacity(n);
                lzfse_rust::decode_bytes(&raw, &mut out).map_err(|e| io::Error::other(format!("LZFSE: {e:?}")))?;
                out.resize(n, 0);
                out
            }
            t => return Err(io::Error::other(format!("DMG: unsupported chunk type {t:#x}"))),
        };
        self.cache = Some((k, data));
        Ok(())
    }
}

impl<R: Read + Seek> Read for Part<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.len {
            return Ok(0);
        }
        let k = match self.chunks.binary_search_by(|c| {
            if self.pos < c.start {
                std::cmp::Ordering::Greater
            } else if self.pos >= c.start + c.len {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Equal
            }
        }) {
            Ok(k) => k,
            Err(_) => {
                // a hole: zeros up to the next chunk
                let next = self.chunks.iter().map(|c| c.start).filter(|&s| s > self.pos).min().unwrap_or(self.len);
                let n = (buf.len() as u64).min(next - self.pos) as usize;
                buf[..n].fill(0);
                self.pos += n as u64;
                return Ok(n);
            }
        };
        self.load(k)?;
        let c = self.chunks[k];
        let data = &self.cache.as_ref().unwrap().1;
        let o = (self.pos - c.start) as usize;
        let n = buf.len().min(data.len() - o);
        buf[..n].copy_from_slice(&data[o..o + n]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl<R: Read + Seek> Seek for Part<'_, R> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let p = match to {
            SeekFrom::Start(p) => p as i64,
            SeekFrom::Current(d) => self.pos as i64 + d,
            SeekFrom::End(d) => self.len as i64 + d,
        };
        self.pos = p.max(0) as u64;
        Ok(self.pos)
    }
}

struct Blkx {
    name: String,
    chunks: Vec<Chunk>,
    len: u64,
}

fn parse_mish(d: &[u8], data_off: u64) -> Option<(Vec<Chunk>, u64)> {
    if d.len() < 204 || &d[0..4] != b"mish" {
        return None;
    }
    let sectors = be64(d, 16);
    let base = be64(d, 24);
    let n = be32(d, 200) as usize;
    let mut v = vec![];
    for i in 0..n {
        let o = 204 + i * 40;
        if o + 40 > d.len() {
            break;
        }
        let typ = be32(d, o);
        if typ == 0xFFFF_FFFF || typ == 0x7FFF_FFFE {
            continue;
        }
        v.push(Chunk { typ, start: be64(d, o + 8) * 512, len: be64(d, o + 16) * 512, coff: data_off + base + be64(d, o + 24), clen: be64(d, o + 32) });
    }
    v.sort_by_key(|c| c.start);
    Some((v, sectors * 512))
}

pub fn walk<R: Read + Seek>(f: &mut R, want: &dyn Fn(&Entry) -> bool, visit: &mut Visit) -> Res<()> {
    let total = f.seek(SeekFrom::End(0))?;
    let k = read_at(f, total - 512, 512)?;
    if &k[0..4] != b"koly" {
        return Err(bad("not a DMG image"));
    }
    let data_off = be64(&k, 24);
    let xml_off = be64(&k, 216);
    let xml_len = be64(&k, 224);
    if xml_len == 0 {
        return Err(bad("This DMG has no XML property list (old format), which is not supported"));
    }
    let xml = String::from_utf8_lossy(&read_at(f, xml_off, xml_len as usize)?).to_string();
    let root = super::xar::parse_xml(&xml)?;
    // plist > dict > (key resource-fork) dict > (key blkx) array > dict*
    let plist = root.kid("plist").ok_or_else(|| bad("DMG: bad plist"))?;
    let top = plist.kid("dict").ok_or_else(|| bad("DMG: bad plist"))?;
    let value_of = |d: &super::xar::Node, key: &str| -> Option<usize> {
        let k = d.kids.iter().position(|n| n.tag == "key" && n.text.trim() == key)?;
        Some(k + 1)
    };
    let rf = value_of(top, "resource-fork").and_then(|i| top.kids.get(i)).ok_or_else(|| bad("DMG: no resource-fork"))?;
    let arr = value_of(rf, "blkx").and_then(|i| rf.kids.get(i)).ok_or_else(|| bad("DMG: no blkx"))?;
    let mut parts = vec![];
    for d in arr.kids.iter().filter(|n| n.tag == "dict") {
        let name = value_of(d, "Name").or_else(|| value_of(d, "CFName")).and_then(|i| d.kids.get(i)).map(|n| n.text.trim().to_string()).unwrap_or_default();
        let Some(data) = value_of(d, "Data").and_then(|i| d.kids.get(i)) else { continue };
        if let Some((chunks, len)) = parse_mish(&b64(&data.text), data_off) {
            parts.push(Blkx { name, chunks, len });
        }
    }
    let skip = ["Driver Descriptor Map", "Apple_partition_map", "Apple_Free", "GPT Header", "GPT Partition Data", "Protective Master Boot Record", "Apple_Boot", "Apple_Driver"];
    let shown: Vec<&Blkx> = parts.iter().filter(|p| p.len > 0 && !skip.iter().any(|s| p.name.contains(s))).collect();
    for (k, p) in shown.iter().enumerate() {
        let mut part = Part { f: &mut *f, chunks: p.chunks.clone(), len: p.len, pos: 0, cache: None };
        let head = read_at(&mut part, 0, 4096.min(p.len as usize)).unwrap_or_default();
        let label = p.name.split(" (").next().unwrap_or(&p.name).trim().replace('/', "_");
        let label = if shown.len() == 1 { label } else { format!("{} - {label}", k + 1) };
        if super::img::fs_kind(&head).map(|k| k != "exFAT").unwrap_or(false) {
            visit(&dir_entry(label.clone(), None), None)?;
            let l = part.len;
            super::img::walk(&mut part, l, &label, want, visit)?;
        } else {
            let e = file_entry(format!("{label}.img"), p.len, None, None);
            emit(&e, want, visit, || Ok(Box::new(part) as Box<dyn Read + '_>))?;
        }
    }
    Ok(())
}
