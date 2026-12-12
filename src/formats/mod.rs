//! Read-only archive and disk-image formats beyond the big ones in `archive.rs`.
//!
//! Every format implements one function, `walk`, which reports each entry and,
//! when the caller wants the data, a reader for it. Listing and extraction are
//! both built on that.
use crate::archive::{ArcError, Entry, Res};
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

mod ecm;
mod cramfs;
mod adc;
mod alz;
mod arj;
mod cab;
mod chm;
mod cpio;
mod dmg;
mod egg;
pub mod img;
mod iso;
mod lzh;
pub mod lzw;
mod lzx;
mod unix;
mod wim;
mod xar;
mod xpress;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fmt {
    Ecm,
    Cramfs,
    Iso,
    Cab,
    Arj,
    Lzh,
    Cpio,
    Ar,
    Rpm,
    Xar,
    Wim,
    Chm,
    Dmg,
    Alz,
    Egg,
    Img,
}

impl Fmt {
    pub fn name(self) -> &'static str {
        match self {
            Fmt::Ecm => "ECM",
            Fmt::Cramfs => "CRAMFS",
            Fmt::Iso => "ISO 9660",
            Fmt::Cab => "CAB",
            Fmt::Arj => "ARJ",
            Fmt::Lzh => "LZH",
            Fmt::Cpio => "CPIO",
            Fmt::Ar => "AR",
            Fmt::Rpm => "RPM",
            Fmt::Xar => "XAR",
            Fmt::Wim => "WIM",
            Fmt::Chm => "CHM",
            Fmt::Dmg => "DMG",
            Fmt::Alz => "ALZ",
            Fmt::Egg => "EGG",
            Fmt::Img => "Disk image",
        }
    }
}

/// File-name based detection.
pub fn detect_name(n: &str) -> Option<Fmt> {
    let ext = n.rsplit('.').next().unwrap_or("");
    Some(match ext {
        "ecm" => Fmt::Ecm,
        "cramfs" => Fmt::Cramfs,
        "iso" => Fmt::Iso,
        "cab" => Fmt::Cab,
        "arj" => Fmt::Arj,
        "lzh" | "lha" => Fmt::Lzh,
        "cpio" => Fmt::Cpio,
        "deb" | "ar" | "a" | "udeb" | "ipk" => Fmt::Ar,
        "rpm" => Fmt::Rpm,
        "xar" | "pkg" | "xip" => Fmt::Xar,
        "wim" | "swm" | "esd" => Fmt::Wim,
        "chm" | "chi" | "chw" => Fmt::Chm,
        "dmg" => Fmt::Dmg,
        "alz" => Fmt::Alz,
        "egg" => Fmt::Egg,
        "img" | "ima" | "vfd" | "fat" | "ntfs" => Fmt::Img,
        _ => return None,
    })
}

/// Magic-byte detection.
pub fn detect_magic(path: &Path) -> Option<Fmt> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut b = vec![0u8; 0x8810];
    let n = read_full(&mut f, &mut b).ok()?;
    let b = &b[..n];
    let at = |o: usize, m: &[u8]| b.len() >= o + m.len() && &b[o..o + m.len()] == m;
    if at(0,b"ECM\0") {Some(Fmt::Ecm)} else if at(0,&[0x45,0x3d,0xcd,0x28]) || at(0,&[0x28,0xcd,0x3d,0x45]) || at(512,&[0x45,0x3d,0xcd,0x28]) || at(512,&[0x28,0xcd,0x3d,0x45]) {Some(Fmt::Cramfs)} else if at(0, b"MSCF") {
        Some(Fmt::Cab)
    } else if at(0, &[0x60, 0xEA]) {
        Some(Fmt::Arj)
    } else if at(2, b"-lh") || at(2, b"-lz") {
        Some(Fmt::Lzh)
    } else if at(0, b"070701") || at(0, b"070702") || at(0, b"070707") || at(0, &[0xC7, 0x71]) {
        Some(Fmt::Cpio)
    } else if at(0, b"!<arch>\n") {
        Some(Fmt::Ar)
    } else if at(0, &[0xED, 0xAB, 0xEE, 0xDB]) {
        Some(Fmt::Rpm)
    } else if at(0, b"xar!") {
        Some(Fmt::Xar)
    } else if at(0, b"MSWIM\0\0\0") {
        Some(Fmt::Wim)
    } else if at(0, b"ITSF") {
        Some(Fmt::Chm)
    } else if at(0, b"ALZ\x01") {
        Some(Fmt::Alz)
    } else if at(0, b"EGGA") {
        Some(Fmt::Egg)
    } else if at(0x8001, b"CD001") {
        Some(Fmt::Iso)
    } else if dmg::is_dmg(path) {
        Some(Fmt::Dmg)
    } else if img::looks_like_image(b) {
        Some(Fmt::Img)
    } else {
        None
    }
}

/// Called for every entry. `data` is `Some` only when `want(entry)` returned true.
pub type Visit<'a> = dyn FnMut(&Entry, Option<&mut dyn Read>) -> Res<()> + 'a;

pub fn walk(fmt: Fmt, path: &Path, pwd: &str, want: &dyn Fn(&Entry) -> bool, visit: &mut Visit) -> Res<()> {
    match fmt {
        Fmt::Ecm => ecm::walk(path,want,visit),
        Fmt::Cramfs => cramfs::walk(&mut open(path)?,want,visit),
        Fmt::Iso => iso::walk(&mut open(path)?, want, visit),
        Fmt::Cab => cab::walk(path, want, visit),
        Fmt::Arj => arj::walk(&mut open(path)?, want, visit),
        Fmt::Lzh => lzh::walk(path, want, visit),
        Fmt::Cpio => cpio::walk(&mut BufReader::new(open(path)?), "", want, visit),
        Fmt::Ar => unix::walk_ar(&mut open(path)?, want, visit),
        Fmt::Rpm => unix::walk_rpm(&mut open(path)?, want, visit),
        Fmt::Xar => xar::walk(&mut open(path)?, want, visit),
        Fmt::Wim => wim::walk(&mut open(path)?, want, visit),
        Fmt::Chm => chm::walk(&mut open(path)?, want, visit),
        Fmt::Dmg => dmg::walk(&mut open(path)?, want, visit),
        Fmt::Alz => alz::walk(&mut open(path)?, pwd, want, visit),
        Fmt::Egg => egg::walk(&mut open(path)?, pwd, want, visit),
        Fmt::Img => {
            let mut f = open(path)?;
            let len = f.seek(SeekFrom::End(0))?;
            img::walk(&mut f, len, "", want, visit)
        }
    }
}

pub fn list(fmt: Fmt, path: &Path, pwd: &str) -> Res<Vec<Entry>> {
    let mut v = vec![];
    walk(fmt, path, pwd, &|_| false, &mut |e, _| {
        v.push(e.clone());
        Ok(())
    })?;
    Ok(v)
}

// ------------------------------------------------------------------ helpers shared by the formats

pub(crate) type Src = crate::archive::Joined;

fn open(path: &Path) -> io::Result<Src> {
    crate::archive::open_src(path)
}

pub(crate) fn read_full(r: &mut dyn Read, buf: &mut [u8]) -> io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

pub(crate) fn bad(msg: impl Into<String>) -> ArcError {
    ArcError::Other(msg.into())
}

pub(crate) fn le16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
pub(crate) fn le32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
pub(crate) fn le64(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}
pub(crate) fn be16(b: &[u8], o: usize) -> u16 {
    u16::from_be_bytes([b[o], b[o + 1]])
}
pub(crate) fn be32(b: &[u8], o: usize) -> u32 {
    u32::from_be_bytes(b[o..o + 4].try_into().unwrap())
}
pub(crate) fn be64(b: &[u8], o: usize) -> u64 {
    u64::from_be_bytes(b[o..o + 8].try_into().unwrap())
}

pub(crate) fn read_at<R: Read + Seek>(r: &mut R, off: u64, len: usize) -> Res<Vec<u8>> {
    r.seek(SeekFrom::Start(off))?;
    let mut v = vec![0u8; len];
    let n = read_full(r, &mut v)?;
    if n != len {
        return Err(bad("unexpected end of file"));
    }
    Ok(v)
}

/// DOS date/time (as in ZIP, ARJ, LZH, ALZ) to Unix time.
pub(crate) fn dos_time(dt: u32) -> Option<i64> {
    let (date, time) = ((dt >> 16) as i64, (dt & 0xFFFF) as i64);
    let (y, m, d) = (1980 + (date >> 9), (date >> 5) & 15, date & 31);
    if !(1..=12).contains(&m) || d == 0 {
        return None;
    }
    let (h, mi, s) = (time >> 11, (time >> 5) & 63, (time & 31) * 2);
    Some(crate::archive::unix_from_civil(y, m, d, h, mi, s))
}

/// Windows FILETIME (100 ns since 1601) to Unix time.
pub(crate) fn filetime(t: u64) -> Option<i64> {
    if t == 0 {
        return None;
    }
    Some((t / 10_000_000) as i64 - 11_644_473_600)
}

pub(crate) fn utf16le(b: &[u8]) -> String {
    let u: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    String::from_utf16_lossy(&u).trim_end_matches('\0').to_string()
}

/// A window of another reader: bytes `start .. start + len`.
pub struct Sub<R> {
    pub inner: R,
    pub start: u64,
    pub len: u64,
    pub pos: u64,
}

impl<R: Read + Seek> Sub<R> {
    pub fn new(inner: R, start: u64, len: u64) -> Self {
        Sub { inner, start, len, pos: 0 }
    }
}

impl<R: Read + Seek> Read for Sub<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.len {
            return Ok(0);
        }
        let n = (buf.len() as u64).min(self.len - self.pos) as usize;
        self.inner.seek(SeekFrom::Start(self.start + self.pos))?;
        let k = self.inner.read(&mut buf[..n])?;
        self.pos += k as u64;
        Ok(k)
    }
}

impl<R: Read + Seek> Seek for Sub<R> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let p = match to {
            SeekFrom::Start(p) => p as i64,
            SeekFrom::Current(d) => self.pos as i64 + d,
            SeekFrom::End(d) => self.len as i64 + d,
        };
        if p < 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "seek before start"));
        }
        self.pos = p as u64;
        Ok(self.pos)
    }
}

/// Read+Seek over a byte vector reference (owned).
pub(crate) type Mem = io::Cursor<Vec<u8>>;

/// Join `prefix` and `name` into an archive path.
pub(crate) fn join(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_string()
    } else {
        format!("{prefix}/{name}")
    }
}

/// Report an entry, providing data only when wanted.
pub(crate) fn emit<'a>(e: &Entry, want: &dyn Fn(&Entry) -> bool, visit: &mut Visit, data: impl FnOnce() -> Res<Box<dyn Read + 'a>>) -> Res<()> {
    if !e.is_dir && want(e) {
        let mut r = data()?;
        visit(e, Some(&mut *r))
    } else {
        visit(e, None)
    }
}

pub(crate) fn dir_entry(path: String, mtime: Option<i64>) -> Entry {
    Entry { path, is_dir: true, size: 0, packed: None, mtime, encrypted: false }
}

pub(crate) fn file_entry(path: String, size: u64, packed: Option<u64>, mtime: Option<i64>) -> Entry {
    Entry { path, is_dir: false, size, packed, mtime, encrypted: false }
}
