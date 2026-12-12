//! ALZip (.alz) archives: stored / deflate / bzip2 entries, optional ZipCrypto.
use super::*;

/// Traditional PKWARE (ZipCrypto) decryption.
pub(crate) struct ZipCrypto {
    k: [u32; 3],
    table: [u32; 256],
}

impl ZipCrypto {
    pub fn new(pwd: &[u8]) -> Self {
        let mut table = [0u32; 256];
        for (i, t) in table.iter_mut().enumerate() {
            let mut c = i as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB88320 ^ (c >> 1) } else { c >> 1 };
            }
            *t = c;
        }
        let mut z = ZipCrypto { k: [0x12345678, 0x23456789, 0x34567890], table };
        for &b in pwd {
            z.update(b);
        }
        z
    }
    fn crc(&self, c: u32, b: u8) -> u32 {
        self.table[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8)
    }
    fn update(&mut self, b: u8) {
        self.k[0] = self.crc(self.k[0], b);
        self.k[1] = self.k[1].wrapping_add(self.k[0] & 0xFF).wrapping_mul(134775813).wrapping_add(1);
        self.k[2] = self.crc(self.k[2], (self.k[1] >> 24) as u8);
    }
    pub fn decrypt(&mut self, buf: &mut [u8]) {
        for b in buf {
            let t = (self.k[2] | 2) as u16;
            let p = *b ^ ((t.wrapping_mul(t ^ 1)) >> 8) as u8;
            self.update(p);
            *b = p;
        }
    }
}

pub fn walk<R: Read + Seek>(f: &mut R, pwd: &str, want: &dyn Fn(&Entry) -> bool, visit: &mut Visit) -> Res<()> {
    let h = read_at(f, 0, 8)?;
    if &h[0..4] != b"ALZ\x01" {
        return Err(bad("not an ALZ archive"));
    }
    let mut pos = 8u64;
    loop {
        let sig = read_at(f, pos, 4)?;
        pos += 4;
        match &sig[..] {
            b"BLZ\x01" => {}
            b"CLZ\x01" | b"CLZ\x02" => return Ok(()),
            b"ALZ\x01" => {
                pos += 4;
                continue;
            }
            _ => return Err(bad("ALZ: bad block signature")),
        }
        let h = read_at(f, pos, 9)?;
        pos += 9;
        let name_len = le16(&h, 0) as usize;
        let attr = h[2];
        let mtime = dos_time(le32(&h, 3));
        let desc = h[7];
        let enc = desc & 0x01 != 0;
        let szb = match desc & 0xF0 {
            0x10 => 1,
            0x20 => 2,
            0x40 => 4,
            0x80 => 8,
            _ => 0,
        };
        let (mut method, mut packed, mut size, mut crc) = (0u8, 0u64, 0u64, 0u32);
        if szb > 0 {
            let x = read_at(f, pos, 6 + 2 * szb)?;
            method = x[0];
            crc = le32(&x, 2);
            let rd = |o: usize| -> u64 {
                let mut v = 0u64;
                for i in 0..szb {
                    v |= (x[o + i] as u64) << (8 * i);
                }
                v
            };
            packed = rd(6);
            size = rd(6 + szb);
            pos += (6 + 2 * szb) as u64;
        }
        let raw_name = read_at(f, pos, name_len)?;
        pos += name_len as u64;
        let name = match std::str::from_utf8(&raw_name) {
            Ok(s) => s.to_string(),
            Err(_) => encoding_rs::EUC_KR.decode(&raw_name).0.into_owned(),
        };
        let name = crate::archive::clean_path(&name.replace('\\', "/"));
        let is_dir = attr & 0x10 != 0 || name.is_empty();
        let mut head = vec![];
        if enc && szb > 0 {
            head = read_at(f, pos, 12)?;
            pos += 12;
        }
        let data_at = pos;
        let data_len = if enc && packed >= 12 && szb > 0 { packed - 12 } else { packed };
        pos += data_len;
        if is_dir {
            if !name.is_empty() {
                visit(&dir_entry(name, mtime), None)?;
            }
            continue;
        }
        let mut e = file_entry(name, size, Some(packed), mtime);
        e.encrypted = enc;
        if !want(&e) {
            visit(&e, None)?;
            continue;
        }
        let mut data = read_at(f, data_at, data_len as usize)?;
        if enc {
            if pwd.is_empty() {
                return Err(ArcError::NeedPassword);
            }
            let mut z = ZipCrypto::new(pwd.as_bytes());
            let mut hh = head.clone();
            z.decrypt(&mut hh);
            if hh[11] != (crc >> 24) as u8 {
                return Err(ArcError::WrongPassword);
            }
            z.decrypt(&mut data);
        }
        let out = match method {
            0 => data,
            2 => {
                let mut v = Vec::with_capacity(size as usize);
                flate2::read::DeflateDecoder::new(&data[..]).read_to_end(&mut v)?;
                v
            }
            1 => {
                let mut v = Vec::with_capacity(size as usize);
                let stream: Vec<u8> = if data.starts_with(b"BZh") { data } else { [b"BZh9".to_vec(), data].concat() };
                bzip2::read::BzDecoder::new(&stream[..]).read_to_end(&mut v).map_err(|e| bad(format!("{}: ALZ bzip2 data not supported ({e})", e_name(&e))))?;
                v
            }
            m => return Err(bad(format!("{}: unsupported ALZ method {m}", e.path))),
        };
        visit(&e, Some(&mut &out[..]))?;
    }
}

fn e_name(e: &io::Error) -> String {
    e.kind().to_string()
}
