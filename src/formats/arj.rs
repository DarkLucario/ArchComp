//! ARJ archives. Methods 1-3 use the same bit stream as LHA "-lh7-" (ARJ was
//! derived from it), so they are decoded with delharc's decoder; method 4 is ARJ's own.
use super::*;
use delharc::decode::Decoder;

const FLAG_GARBLED: u8 = 0x01;

struct Header {
    data: Vec<u8>,
}

fn read_header<R: Read>(r: &mut R) -> Res<Option<Header>> {
    let mut m = [0u8; 4];
    if read_full(r, &mut m)? < 4 {
        return Ok(None);
    }
    if m[0] != 0x60 || m[1] != 0xEA {
        return Err(bad("bad ARJ header"));
    }
    let size = u16::from_le_bytes([m[2], m[3]]) as usize;
    if size == 0 {
        return Ok(None); // end of archive
    }
    if size > 2600 {
        return Err(bad("bad ARJ header size"));
    }
    let mut data = vec![0u8; size];
    if read_full(r, &mut data)? != size {
        return Err(bad("truncated ARJ header"));
    }
    let mut crc = [0u8; 4];
    read_full(r, &mut crc)?;
    if crc32(&data) != u32::from_le_bytes(crc) {
        return Err(bad("ARJ header CRC error"));
    }
    // extended headers
    loop {
        let mut l = [0u8; 2];
        read_full(r, &mut l)?;
        let n = u16::from_le_bytes(l) as usize;
        if n == 0 {
            break;
        }
        io::copy(&mut r.take(n as u64 + 4), &mut io::sink())?;
    }
    Ok(Some(Header { data }))
}

fn crc32(b: &[u8]) -> u32 {
    let mut h = flate2::Crc::new();
    h.update(b);
    h.sum()
}

pub fn walk<R: Read + Seek>(f: &mut R, want: &dyn Fn(&Entry) -> bool, visit: &mut Visit) -> Res<()> {
    f.seek(SeekFrom::Start(0))?;
    // main archive header
    if read_header(f)?.is_none() {
        return Err(bad("empty ARJ archive"));
    }
    loop {
        let Some(h) = read_header(f)? else { return Ok(()) };
        let d = &h.data;
        let first = d[0] as usize;
        let flags = d[4];
        let method = d[5];
        let ftype = d[6];
        let mtime = dos_time(le32(d, 8));
        let packed = le32(d, 12) as u64;
        let size = le32(d, 16) as u64;
        let crc = le32(d, 20);
        let nstart = first.min(d.len());
        let nend = d[nstart..].iter().position(|&c| c == 0).map(|k| nstart + k).unwrap_or(d.len());
        let name = crate::archive::clean_path(&String::from_utf8_lossy(&d[nstart..nend]).replace('\\', "/"));
        let data_at = f.stream_position()?;
        match ftype {
            3 => visit(&dir_entry(name, mtime), None)?,
            0 | 1 => {
                let mut e = file_entry(name, size, Some(packed), mtime);
                e.encrypted = flags & FLAG_GARBLED != 0;
                if want(&e) {
                    if e.encrypted {
                        return Err(bad("Encrypted (garbled) ARJ files are not supported"));
                    }
                    let mut comp = Sub::new(&mut *f, data_at, packed);
                    let out = match method {
                        0 => {
                            let mut v = Vec::with_capacity(size as usize);
                            comp.read_to_end(&mut v)?;
                            v
                        }
                        1..=3 => {
                            let mut dec = delharc::decode::Lh7Decoder::new(BufReader::new(comp));
                            let mut v = vec![0u8; size as usize];
                            dec.fill_buffer(&mut v).map_err(|e| bad(format!("{}: {e}", e_path(&e_name(&h)))))?;
                            v
                        }
                        4 => decode_fastest(&mut BufReader::new(comp), size as usize)?,
                        m => return Err(bad(format!("unsupported ARJ method {m}"))),
                    };
                    if crc32(&out) != crc {
                        return Err(bad(format!("{}: CRC error", e.path)));
                    }
                    visit(&e, Some(&mut io::Cursor::new(out)))?;
                } else {
                    visit(&e, None)?;
                }
            }
            _ => {}
        }
        f.seek(SeekFrom::Start(data_at + packed))?;
    }
}

fn e_name(h: &Header) -> String {
    let d = &h.data;
    let s = (d[0] as usize).min(d.len());
    String::from_utf8_lossy(&d[s..]).split('\0').next().unwrap_or("").to_string()
}
fn e_path(s: &str) -> String {
    s.to_string()
}

/// MSB-first bit reader.
struct Bits<'a, R: Read> {
    r: &'a mut R,
    buf: u64,
    n: u32,
}

impl<R: Read> Bits<'_, R> {
    fn bits(&mut self, k: u32) -> io::Result<u32> {
        while self.n < k {
            let mut b = [0u8; 1];
            let got = self.r.read(&mut b)?;
            self.buf = (self.buf << 8) | if got == 1 { b[0] as u64 } else { 0 };
            self.n += 8;
        }
        self.n -= k;
        Ok(((self.buf >> self.n) & ((1u64 << k) - 1)) as u32)
    }
}

/// ARJ method 4 ("fastest"): unary-prefixed lengths and positions.
fn decode_fastest<R: Read>(r: &mut R, size: usize) -> Res<Vec<u8>> {
    const THRESHOLD: usize = 3;
    let mut b = Bits { r, buf: 0, n: 0 };
    let mut out: Vec<u8> = Vec::with_capacity(size);
    let var = |b: &mut Bits<R>, start: u32, stop: u32| -> io::Result<u32> {
        let mut plus = 0u32;
        let mut pwr = 1u32 << start;
        let mut width = start;
        while width < stop {
            if b.bits(1)? == 0 {
                break;
            }
            plus += pwr;
            pwr <<= 1;
            width += 1;
        }
        let v = if width != 0 { b.bits(width)? } else { 0 };
        Ok(v + plus)
    };
    while out.len() < size {
        let c = var(&mut b, 0, 7)? as usize;
        if c == 0 {
            out.push(b.bits(8)? as u8);
        } else {
            let len = c - 1 + THRESHOLD;
            let dist = var(&mut b, 9, 13)? as usize + 1;
            if dist > out.len() {
                return Err(bad("corrupt ARJ data"));
            }
            for _ in 0..len {
                if out.len() >= size {
                    break;
                }
                let v = out[out.len() - dist];
                out.push(v);
            }
        }
    }
    Ok(out)
}
