//! Archive engine: list / extract / test / compress for zip, 7z, tar(.gz/.bz2/.xz/.zst/.lz4)
//! and single-stream gz/bz2/xz/zst/lz4. Pure Rust, no C code.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Zip,
    SevenZ,
    Tar,
    TarGz,
    TarBz2,
    TarXz,
    TarZst,
    TarLz4,
    Gz,
    Bz2,
    Xz,
    Zst,
    Lz4,
    Rar,
    /// Unix compress (.Z) / lzip (.lz) / raw LZMA (.lzma) and their tar forms
    Z,
    TarZ,
    Lz,
    TarLz,
    Lzma,
    TarLzma,
    /// Read-only formats from `formats`
    Fmt(crate::formats::Fmt),
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Zip => "ZIP",
            Kind::SevenZ => "7z",
            Kind::Tar => "TAR",
            Kind::TarGz => "TAR + GZip",
            Kind::TarBz2 => "TAR + BZip2",
            Kind::TarXz => "TAR + XZ",
            Kind::TarZst => "TAR + Zstandard",
            Kind::TarLz4 => "TAR + LZ4",
            Kind::Gz => "GZip",
            Kind::Bz2 => "BZip2",
            Kind::Xz => "XZ",
            Kind::Zst => "Zstandard",
            Kind::Lz4 => "LZ4",
            Kind::Rar => "RAR",
            Kind::Z => "Unix compress (.Z)",
            Kind::TarZ => "TAR + compress",
            Kind::Lz => "lzip",
            Kind::TarLz => "TAR + lzip",
            Kind::Lzma => "LZMA",
            Kind::TarLzma => "TAR + LZMA",
            Kind::Fmt(f) => f.name(),
        }
    }
    pub fn is_tar(self) -> bool {
        matches!(self, Kind::Tar | Kind::TarGz | Kind::TarBz2 | Kind::TarXz | Kind::TarZst | Kind::TarLz4 | Kind::TarZ | Kind::TarLz | Kind::TarLzma)
    }
    #[allow(dead_code)]
    pub fn single(self) -> bool {
        matches!(self, Kind::Gz | Kind::Bz2 | Kind::Xz | Kind::Zst | Kind::Lz4 | Kind::Z | Kind::Lz | Kind::Lzma)
    }
}

/// Detect archive kind from the file name only (cheap; used for list icons).
pub fn detect_name(n: &str) -> Option<Kind> {
    let n = n.to_lowercase();
    // split parts: "name.7z.001" -> look at "name.7z"
    if let Some((stem, _)) = numeric_split(&n) {
        return detect_name(&stem);
    }
    if crate::splitzip::is_part(&n) { return Some(Kind::Zip); }
    if is_old_rar_volume(&n) {
        return Some(Kind::Rar);
    }
    if n.ends_with(".tar.gz") || n.ends_with(".tgz") {
        Some(Kind::TarGz)
    } else if n.ends_with(".tar.bz2") || n.ends_with(".tbz2") || n.ends_with(".tbz") {
        Some(Kind::TarBz2)
    } else if n.ends_with(".tar.xz") || n.ends_with(".txz") {
        Some(Kind::TarXz)
    } else if n.ends_with(".tar.zst") || n.ends_with(".tzst") {
        Some(Kind::TarZst)
    } else if n.ends_with(".tar.lz4") {
        Some(Kind::TarLz4)
    } else if n.ends_with(".tar.z") || n.ends_with(".taz") {
        Some(Kind::TarZ)
    } else if n.ends_with(".tar.lz") || n.ends_with(".tlz") {
        Some(Kind::TarLz)
    } else if n.ends_with(".tar.lzma") {
        Some(Kind::TarLzma)
    } else if n.ends_with(".tar") {
        Some(Kind::Tar)
    } else if n.ends_with(".7z") {
        Some(Kind::SevenZ)
    } else if [".zip", ".zipx", ".jar", ".apk", ".aab", ".ipa", ".xpi", ".crx", ".appx", ".msix", ".nupkg", ".vsix", ".whl", ".kmz", ".3mf", ".cbz", ".apks", ".xapk", ".apkm", ".aar", ".epub", ".cbz", ".docx", ".xlsx", ".pptx", ".odt", ".ods", ".odp", ".obb"]
        .iter()
        .any(|e| n.ends_with(e))
    {
        Some(Kind::Zip)
    } else if n.ends_with(".gz") {
        Some(Kind::Gz)
    } else if n.ends_with(".bz2") {
        Some(Kind::Bz2)
    } else if n.ends_with(".xz") {
        Some(Kind::Xz)
    } else if n.ends_with(".zst") {
        Some(Kind::Zst)
    } else if n.ends_with(".lz4") {
        Some(Kind::Lz4)
    } else if n.ends_with(".rar") || n.ends_with(".cbr") {
        Some(Kind::Rar)
    } else if n.ends_with(".z") {
        Some(Kind::Z)
    } else if n.ends_with(".lz") {
        Some(Kind::Lz)
    } else if n.ends_with(".lzma") {
        Some(Kind::Lzma)
    } else {
        crate::formats::detect_name(&n).map(Kind::Fmt)
    }
}

/// Detect archive kind from the file name, falling back to magic bytes.
pub fn detect(path: &Path) -> Option<Kind> {
    let by_ext = detect_name(&path.file_name()?.to_string_lossy());
    if by_ext.is_some() {
        return by_ext;
    }
    // magic sniffing for unknown extensions
    let mut b = [0u8; 8];
    let mut f = File::open(path).ok()?;
    let n = f.read(&mut b).ok()?;
    let b = &b[..n];
    if b.starts_with(b"PK\x03\x04") || b.starts_with(b"PK\x05\x06") {
        Some(Kind::Zip)
    } else if b.starts_with(&[b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C]) {
        Some(Kind::SevenZ)
    } else if b.starts_with(b"Rar!\x1a\x07") {
        Some(Kind::Rar)
    } else if b.starts_with(&[0x1F, 0x8B]) {
        Some(Kind::Gz)
    } else if b.starts_with(b"BZh") {
        Some(Kind::Bz2)
    } else if b.starts_with(&[0xFD, b'7', b'z', b'X', b'Z', 0]) {
        Some(Kind::Xz)
    } else if b.starts_with(&[0x28, 0xB5, 0x2F, 0xFD]) {
        Some(Kind::Zst)
    } else if b.starts_with(&[0x1F, 0x9D]) {
        Some(Kind::Z)
    } else if b.starts_with(b"LZIP") {
        Some(Kind::Lz)
    } else {
        crate::formats::detect_magic(path).map(Kind::Fmt)
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    /// '/'-separated path inside the archive, no leading or trailing slash
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub packed: Option<u64>,
    pub mtime: Option<i64>,
    pub encrypted: bool,
}

#[derive(Debug)]
pub enum ArcError {
    NeedPassword,
    WrongPassword,
    Cancelled,
    Other(String),
}

impl std::fmt::Display for ArcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ArcError::NeedPassword => write!(f, "This archive is password protected"),
            ArcError::WrongPassword => write!(f, "Wrong password"),
            ArcError::Cancelled => write!(f, "Cancelled"),
            ArcError::Other(s) => write!(f, "{s}"),
        }
    }
}

impl std::error::Error for ArcError {}

impl From<io::Error> for ArcError {
    fn from(e: io::Error) -> Self {
        if e.kind() == io::ErrorKind::Interrupted && e.to_string() == "cancelled" {
            ArcError::Cancelled
        } else {
            ArcError::Other(e.to_string())
        }
    }
}

impl From<zip::result::ZipError> for ArcError {
    fn from(e: zip::result::ZipError) -> Self {
        use zip::result::ZipError as Z;
        match e {
            Z::InvalidPassword => ArcError::WrongPassword,
            Z::UnsupportedArchive(m) if m == Z::PASSWORD_REQUIRED => ArcError::NeedPassword,
            Z::Io(io) => io.into(),
            other => ArcError::Other(other.to_string()),
        }
    }
}

impl From<sevenz_rust2::Error> for ArcError {
    fn from(e: sevenz_rust2::Error) -> Self {
        use sevenz_rust2::Error as S;
        match e {
            S::PasswordRequired => ArcError::NeedPassword,
            S::MaybeBadPassword(_) => ArcError::WrongPassword,
            S::Io(io, _) | S::FileOpen(io, _) => io.into(),
            other => ArcError::Other(other.to_string()),
        }
    }
}

pub type Res<T> = Result<T, ArcError>;

/// Shared progress + cancellation state for background operations.
#[derive(Default)]
pub struct Progress {
    pub done: AtomicU64,
    pub total: AtomicU64,
    pub current: Mutex<String>,
    pub cancel: Arc<AtomicBool>,
}

impl Progress {
    pub fn set_name(&self, s: &str) {
        if let Ok(mut c) = self.current.lock() {
            c.clear();
            c.push_str(s);
        }
    }
    pub fn add(&self, n: u64) {
        self.done.fetch_add(n, Ordering::Relaxed);
    }
    pub fn check(&self) -> io::Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"))
        } else {
            Ok(())
        }
    }
    pub fn fraction(&self) -> f32 {
        let t = self.total.load(Ordering::Relaxed);
        if t == 0 {
            0.0
        } else {
            (self.done.load(Ordering::Relaxed) as f64 / t as f64).min(1.0) as f32
        }
    }
}

/// Copy with progress/cancel. Returns bytes copied.
pub fn pcopy(r: &mut dyn Read, w: &mut dyn Write, p: &Progress) -> io::Result<u64> {
    let mut buf = vec![0u8; 256 * 1024];
    let mut n = 0u64;
    loop {
        p.check()?;
        let k = match r.read(&mut buf) {
            Ok(0) => break,
            Ok(k) => k,
            Err(e) if e.kind() == io::ErrorKind::Interrupted && e.to_string() != "cancelled" => continue,
            Err(e) => return Err(e),
        };
        w.write_all(&buf[..k])?;
        n += k as u64;
        p.add(k as u64);
    }
    Ok(n)
}

/// Reader wrapper counting compressed bytes consumed (for progress on streams).
struct CountingReader<R> {
    inner: R,
    p: *const Progress,
}
unsafe impl<R: Send> Send for CountingReader<R> {}
impl<R: Read> Read for CountingReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let p = unsafe { &*self.p };
        p.check()?;
        let n = self.inner.read(buf)?;
        p.add(n as u64);
        Ok(n)
    }
}

fn decoder<'a>(kind: Kind, r: Box<dyn Read + 'a>) -> Res<Box<dyn Read + 'a>> {
    Ok(match kind {
        Kind::Tar => r,
        Kind::TarGz | Kind::Gz => Box::new(flate2::read::MultiGzDecoder::new(BufReader::new(r))),
        Kind::TarBz2 | Kind::Bz2 => Box::new(bzip2::read::MultiBzDecoder::new(BufReader::new(r))),
        Kind::TarXz | Kind::Xz => Box::new(lzma_rust2::XzReader::new(BufReader::new(r), true)),
        Kind::TarZst | Kind::Zst => Box::new(ruzstd::decoding::StreamingDecoder::new(BufReader::new(r)).map_err(|e| ArcError::Other(e.to_string()))?),
        Kind::TarLz4 | Kind::Lz4 => Box::new(lz4_flex::frame::FrameDecoder::new(BufReader::new(r))),
        Kind::TarZ | Kind::Z => Box::new(crate::formats::lzw::ZReader::new(BufReader::new(r))?),
        Kind::TarLz | Kind::Lz => Box::new(lzma_rust2::LzipReader::new(BufReader::new(r))),
        Kind::TarLzma | Kind::Lzma => Box::new(lzma_rust2::LzmaReader::new_mem_limit(BufReader::new(r), u32::MAX, None).map_err(|e| ArcError::Other(e.to_string()))?),
        _ => return Err(ArcError::Other("not a stream format".into())),
    })
}

fn single_name(archive: &Path) -> String {
    let mut n = archive.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    if let Some((stem, _)) = numeric_split(&n) {
        n = stem;
    }
    match n.rfind('.') {
        Some(i) if i > 0 => n[..i].to_string(),
        _ => format!("{n}.out"),
    }
}

pub fn clean_path(p: &str) -> String {
    clean(p)
}

fn clean(p: &str) -> String {
    p.replace('\\', "/").trim_start_matches("./").trim_matches('/').to_string()
}

/// Make a safe relative path from an archive path (no "..", no absolute).
fn safe_rel(p: &str) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for c in p.split('/') {
        match c {
            "" | "." => {}
            ".." => return None,
            c => out.push(c),
        }
    }
    if out.as_os_str().is_empty() {
        None
    } else {
        Some(out)
    }
}

// ------------------------------------------------------------------ dates

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

pub fn unix_from_civil(y: i64, m: i64, d: i64, h: i64, mi: i64, s: i64) -> i64 {
    days_from_civil(y, m, d) * 86400 + h * 3600 + mi * 60 + s
}

pub fn civil_from_unix(t: i64) -> (i64, u32, u32, u32, u32, u32) {
    let days = t.div_euclid(86400);
    let secs = t.rem_euclid(86400);
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d, (secs / 3600) as u32, ((secs % 3600) / 60) as u32, (secs % 60) as u32)
}

fn zip_time(dt: Option<zip::DateTime>) -> Option<i64> {
    let d = dt?;
    Some(days_from_civil(d.year() as i64, d.month() as i64, d.day() as i64) * 86400 + d.hour() as i64 * 3600 + d.minute() as i64 * 60 + d.second() as i64)
}

fn to_zip_time(t: i64) -> Option<zip::DateTime> {
    let (y, mo, d, h, mi, s) = civil_from_unix(t);
    zip::DateTime::from_date_and_time(y.clamp(1980, 2107) as u16, mo as u8, d as u8, h as u8, mi as u8, s as u8).ok()
}

fn file_mtime(p: &Path) -> Option<i64> {
    fs::metadata(p).ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs() as i64)
}

fn nt_to_unix(t: sevenz_rust2::NtTime) -> Option<i64> {
    let st: std::time::SystemTime = t.into();
    st.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs() as i64)
}

// ------------------------------------------------------------------ list

pub fn list(path: &Path, kind: Kind, pwd: &str) -> Res<Vec<Entry>> {
    let first = first_volume(path);
    check_parts(&first)?;
    list_inner(&first, kind, pwd).map_err(|e| parts_hint(&first, e))
}

/// Character sets for ZIP file names that were not stored as UTF-8 (the job libiconv
/// does in other archivers). 0 = automatic (UTF-8, else IBM437 as the ZIP spec says).
pub const CHARSETS: [&str; 14] = [
    "Automatic (UTF-8 / CP437)",
    "Shift_JIS (Japanese)",
    "GBK (Chinese, simplified)",
    "Big5 (Chinese, traditional)",
    "EUC-KR (Korean)",
    "windows-1251 (Cyrillic)",
    "IBM866 (Cyrillic, DOS)",
    "windows-1250 (Central European)",
    "windows-1252 (Western)",
    "windows-1253 (Greek)",
    "windows-1254 (Turkish)",
    "windows-1255 (Hebrew)",
    "windows-1256 (Arabic)",
    "windows-874 (Thai)",
];
pub static ZIP_CHARSET: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

fn zname<R: Read>(f: &zip::read::ZipFile<R>) -> String {
    let cs = ZIP_CHARSET.load(Ordering::Relaxed) as usize;
    let raw = f.name_raw();
    if cs == 0 || cs >= CHARSETS.len() || std::str::from_utf8(raw).is_ok() {
        return f.name().map(|s| s.to_string()).unwrap_or_default();
    }
    decode_name(raw, cs)
}

pub fn decode_name(raw: &[u8], cs: usize) -> String {
    let label = CHARSETS[cs].split(' ').next().unwrap_or("");
    match encoding_rs::Encoding::for_label(label.as_bytes()) {
        Some(e) => e.decode_without_bom_handling(raw).0.into_owned(),
        None => String::from_utf8_lossy(raw).into_owned(),
    }
}

fn list_inner(path: &Path, kind: Kind, pwd: &str) -> Res<Vec<Entry>> {
    let mut v = match kind {
        Kind::Rar => rar_list(path, pwd)?,
        Kind::Fmt(f) => crate::formats::list(f, path, pwd)?,
        Kind::Zip => {
            let mut z = zip::ZipArchive::new(BufReader::new(open_src(path)?))?;
            let mut v = Vec::with_capacity(z.len());
            for i in 0..z.len() {
                let f = z.by_index_raw(i)?;
                v.push(Entry {
                    path: clean(&zname(&f)),
                    is_dir: f.is_dir(),
                    size: f.size(),
                    packed: Some(f.compressed_size()),
                    mtime: zip_time(f.last_modified()),
                    encrypted: f.encrypted(),
                });
            }
            v
        }
        Kind::SevenZ => {
            let pw = if pwd.is_empty() { sevenz_rust2::Password::empty() } else { sevenz_rust2::Password::new(pwd) };
            let a = sevenz_rust2::Archive::read(&mut BufReader::new(open_src(path)?), &pw)?;
            let enc = a.blocks.iter().any(|b| b.coders.iter().any(|c| c.encoder_method_id() == sevenz_rust2::EncoderMethod::AES256_SHA256.id()));
            a.files
                .iter()
                .filter(|f| !f.is_anti_item)
                .map(|f| Entry {
                    path: clean(&f.name),
                    is_dir: f.is_directory,
                    size: f.size,
                    packed: None,
                    mtime: if f.has_last_modified_date { nt_to_unix(f.last_modified_date) } else { None },
                    encrypted: enc,
                })
                .collect()
        }
        k if k.is_tar() => {
            let r = decoder(k, Box::new(BufReader::new(open_src(path)?)))?;
            let mut t = tar::Archive::new(r);
            let mut v = vec![];
            for e in t.entries()? {
                let e = e?;
                let h = e.header();
                let p = e.path().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
                let is_dir = h.entry_type().is_dir();
                if !(is_dir || h.entry_type().is_file() || h.entry_type().is_symlink()) {
                    continue;
                }
                v.push(Entry { path: clean(&p), is_dir, size: h.size().unwrap_or(0), packed: None, mtime: h.mtime().ok().map(|m| m as i64), encrypted: false });
            }
            v
        }
        k => {
            // single stream: size unknown without decoding; decode to count
            let mut r = decoder(k, Box::new(BufReader::new(open_src(path)?)))?;
            let size = io::copy(&mut r, &mut io::sink())?;
            vec![Entry { path: single_name(path), is_dir: false, size, packed: Some(src_len(path)), mtime: file_mtime(path), encrypted: false }]
        }
    };
    v.retain(|e| !e.path.is_empty());
    // synthesize missing parent directories
    let mut have: HashSet<String> = v.iter().filter(|e| e.is_dir).map(|e| e.path.clone()).collect();
    let mut extra = vec![];
    for e in &v {
        let mut p = e.path.as_str();
        while let Some(i) = p.rfind('/') {
            p = &p[..i];
            if have.insert(p.to_string()) {
                extra.push(Entry { path: p.to_string(), is_dir: true, size: 0, packed: None, mtime: None, encrypted: false });
            }
        }
    }
    v.extend(extra);
    Ok(v)
}

// ------------------------------------------------------------------ extract / test

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Overwrite {
    Replace,
    Skip,
    Rename,
}

/// `only`: if Some, extract only entries whose path equals or lies under one of these.
/// `strip`: path prefix to remove (for extracting a sub-folder's content).
pub struct ExtractOpts<'a> {
    pub dest: &'a Path,
    pub pwd: &'a str,
    pub only: Option<&'a [String]>,
    pub strip: &'a str,
    pub overwrite: Overwrite,
    pub test_only: bool,
}

fn wanted(path: &str, only: Option<&[String]>) -> bool {
    match only {
        None => true,
        Some(sel) => sel.iter().any(|s| path == s || path.starts_with(&format!("{s}/"))),
    }
}

fn target(o: &ExtractOpts, path: &str) -> Option<PathBuf> {
    let rel = if !o.strip.is_empty() {
        path.strip_prefix(o.strip).map(|s| s.trim_start_matches('/')).unwrap_or(path)
    } else {
        path
    };
    Some(o.dest.join(safe_rel(rel)?))
}

fn resolve_conflict(p: PathBuf, ow: Overwrite) -> Option<PathBuf> {
    if !p.exists() {
        return Some(p);
    }
    match ow {
        Overwrite::Replace => Some(p),
        Overwrite::Skip => None,
        Overwrite::Rename => Some(unique_path(&p)),
    }
}

pub fn unique_path(p: &Path) -> PathBuf {
    if !p.exists() {
        return p.to_path_buf();
    }
    let parent = p.parent().unwrap_or(Path::new("/"));
    let name = p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let (stem, ext) = match name.find('.') {
        Some(i) if i > 0 => (name[..i].to_string(), name[i..].to_string()),
        _ => (name.clone(), String::new()),
    };
    for k in 1.. {
        let c = parent.join(format!("{stem} ({k}){ext}"));
        if !c.exists() {
            return c;
        }
    }
    unreachable!()
}

fn write_entry(o: &ExtractOpts, path: &str, is_dir: bool, mtime: Option<i64>, r: &mut dyn Read, p: &Progress) -> Res<()> {
    p.set_name(path);
    if o.test_only {
        if !is_dir {
            pcopy(r, &mut io::sink(), p)?;
        }
        return Ok(());
    }
    let Some(t) = target(o, path) else { return Ok(()) };
    if is_dir {
        fs::create_dir_all(&t)?;
        return Ok(());
    }
    if let Some(parent) = t.parent() {
        fs::create_dir_all(parent)?;
    }
    let Some(t) = resolve_conflict(t, o.overwrite) else {
        pcopy(r, &mut io::sink(), p)?;
        return Ok(());
    };
    let res = (|| -> io::Result<()> {
        let mut w = BufWriter::with_capacity(256 * 1024, File::create(&t)?);
        pcopy(r, &mut w, p)?;
        w.flush()
    })();
    if let Err(e) = res {
        let _ = fs::remove_file(&t);
        return Err(e.into());
    }
    if let Some(m) = mtime {
        let _ = filetime::set_file_mtime(&t, filetime::FileTime::from_unix_time(m, 0));
    }
    Ok(())
}

/// Does `pwd` open this archive? Tests the smallest encrypted file only.
pub fn check_password(path: &Path, kind: Kind, entries: &[Entry], pwd: &str) -> bool {
    let Some(e) = entries.iter().filter(|e| e.encrypted && !e.is_dir).min_by_key(|e| e.size) else {
        return list(path, kind, pwd).is_ok();
    };
    let only = vec![e.path.clone()];
    let o = ExtractOpts { dest: Path::new("/"), pwd, only: Some(&only), strip: "", overwrite: Overwrite::Skip, test_only: true };
    extract(path, kind, &o, &Progress::default()).is_ok()
}

pub fn extract(path: &Path, kind: Kind, o: &ExtractOpts, p: &Progress) -> Res<()> {
    let first = first_volume(path);
    check_parts(&first)?;
    extract_inner(&first, kind, o, p).map_err(|e| parts_hint(&first, e))
}

fn extract_inner(path: &Path, kind: Kind, o: &ExtractOpts, p: &Progress) -> Res<()> {
    match kind {
        Kind::Rar => rar_extract(path, o, p)?,
        Kind::Fmt(f) => {
            let only = o.only;
            let mut total = 0u64;
            if let Ok(v) = crate::formats::list(f, path, o.pwd) {
                total = v.iter().filter(|e| !e.is_dir && wanted(&e.path, only)).map(|e| e.size).sum();
            }
            p.total.store(total.max(1), Ordering::Relaxed);
            crate::formats::walk(f, path, o.pwd, &|e| wanted(&e.path, only), &mut |e, data| {
                p.check()?;
                if e.path.is_empty() || !wanted(&e.path, only) {
                    return Ok(());
                }
                p.set_name(&e.path);
                match data {
                    Some(r) => write_entry(o, &e.path, false, e.mtime, r, p),
                    None if e.is_dir => write_entry(o, &e.path, true, e.mtime, &mut io::empty(), p),
                    None => Ok(()),
                }
            })?;
        }
        Kind::Zip => {
            let mut z = zip::ZipArchive::new(BufReader::new(open_src(path)?))?;
            let mut total = 0;
            for i in 0..z.len() {
                let f = z.by_index_raw(i)?;
                if wanted(&clean(&zname(&f)), o.only) {
                    total += f.size();
                }
            }
            p.total.store(total, Ordering::Relaxed);
            for i in 0..z.len() {
                p.check()?;
                let (name, enc) = {
                    let f = z.by_index_raw(i)?;
                    (clean(&zname(&f)), f.encrypted())
                };
                if name.is_empty() || !wanted(&name, o.only) {
                    continue;
                }
                if enc && o.pwd.is_empty() {
                    return Err(ArcError::NeedPassword);
                }
                let mut f = if enc { z.by_index_decrypt(i, o.pwd.as_bytes())? } else { z.by_index(i)? };
                let is_dir = f.is_dir();
                let mt = zip_time(f.last_modified());
                match write_entry(o, &name, is_dir, mt, &mut f, p) {
                    Err(ArcError::Other(m)) if enc && m.to_lowercase().contains("checksum") => return Err(ArcError::WrongPassword),
                    r => r?,
                }
            }
        }
        Kind::SevenZ => {
            let pw = if o.pwd.is_empty() { sevenz_rust2::Password::empty() } else { sevenz_rust2::Password::new(o.pwd) };
            let mut r = sevenz_rust2::ArchiveReader::new(BufReader::new(open_src(path)?), pw)?;
            let total: u64 = r.archive().files.iter().filter(|f| wanted(&clean(&f.name), o.only)).map(|f| f.size).sum();
            p.total.store(total, Ordering::Relaxed);
            let mut err: Option<ArcError> = None;
            let res = r.for_each_entries(|e, rd| {
                let name = clean(&e.name);
                if name.is_empty() || e.is_anti_item || !wanted(&name, o.only) {
                    // must still drain for solid blocks
                    io::copy(rd, &mut io::sink())?;
                    return Ok(true);
                }
                let mt = if e.has_last_modified_date { nt_to_unix(e.last_modified_date) } else { None };
                match write_entry(o, &name, e.is_directory, mt, rd, p) {
                    Ok(()) => Ok(true),
                    Err(x) => {
                        err = Some(x);
                        Ok(false)
                    }
                }
            });
            if let Some(e) = err {
                return Err(e);
            }
            res?;
        }
        k if k.is_tar() => {
            let size = src_len(path);
            p.total.store(size, Ordering::Relaxed);
            // progress counted on compressed input
            let counting = CountingReader { inner: BufReader::new(open_src(path)?), p: p as *const Progress };
            let r = decoder(k, Box::new(counting))?;
            let mut t = tar::Archive::new(r);
            let silent = Progress::default();
            for e in t.entries()? {
                p.check()?;
                let mut e = e?;
                let name = clean(&e.path().map(|x| x.to_string_lossy().to_string()).unwrap_or_default());
                let et = e.header().entry_type();
                if name.is_empty() || !wanted(&name, o.only) {
                    continue;
                }
                let mt = e.header().mtime().ok().map(|m| m as i64);
                if et.is_symlink() {
                    if !o.test_only {
                        if let (Some(t), Ok(Some(link))) = (target(o, &name), e.link_name()) {
                            if let Some(parent) = t.parent() {
                                fs::create_dir_all(parent)?;
                            }
                            let _ = fs::remove_file(&t);
                            #[cfg(unix)] let _ = std::os::unix::fs::symlink(link, &t);
                            #[cfg(windows)] let _ = std::os::windows::fs::symlink_file(link, &t);
                        }
                    }
                    continue;
                }
                if !(et.is_dir() || et.is_file()) {
                    continue;
                }
                p.set_name(&name);
                write_entry(o, &name, et.is_dir(), mt, &mut e, &silent)?;
            }
        }
        k => {
            let size = src_len(path);
            p.total.store(size, Ordering::Relaxed);
            let counting = CountingReader { inner: BufReader::new(open_src(path)?), p: p as *const Progress };
            let mut r = decoder(k, Box::new(counting))?;
            let name = single_name(path);
            let silent = Progress::default();
            write_entry(o, &name, false, file_mtime(path), &mut r, &silent)?;
        }
    }
    Ok(())
}

// ------------------------------------------------------------------ compress

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    SevenZ,
    Zip,
    Tar,
    TarGz,
    TarBz2,
    TarXz,
    TarLz4,
    Gz,
    Bz2,
    Xz,
    Lz4,
    TarZst,
    TarLz,
    Zst,
    Lz,
    Cso,
    ChdCd,
    ChdDvd,
    Rvz,
    AutoZip,
}

impl Format {
    pub const ALL: [Format; 20] = [
        Format::SevenZ,
        Format::Zip,
        Format::Tar,
        Format::TarGz,
        Format::TarBz2,
        Format::TarXz,
        Format::TarZst,
        Format::TarLz,
        Format::TarLz4,
        Format::Gz,
        Format::Bz2,
        Format::Xz,
        Format::Zst,
        Format::Lz,
        Format::Lz4,
        Format::Cso,
        Format::ChdCd,
        Format::ChdDvd,
        Format::Rvz,
        Format::AutoZip,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Format::SevenZ => "7z",
            Format::Zip => "zip",
            Format::Tar => "tar",
            Format::TarGz => "tar.gz",
            Format::TarBz2 => "tar.bz2",
            Format::TarXz => "tar.xz",
            Format::TarLz4 => "tar.lz4",
            Format::Gz => "gzip",
            Format::Bz2 => "bzip2",
            Format::Xz => "xz",
            Format::Lz4 => "lz4",
            Format::TarZst => "tar.zst",
            Format::TarLz => "tar.lz",
            Format::Zst => "zstd",
            Format::Lz => "lzip",
            Format::Cso => "CSO (PSP ISO)",
            Format::ChdCd => "CHD (CD · CUE/BIN)",
            Format::ChdDvd => "CHD (DVD ISO)",
            Format::Rvz => "RVZ (GameCube/Wii ISO)",
            Format::AutoZip => "AutoComp ZIP",
        }
    }
    pub fn ext(self) -> &'static str {
        match self {
            Format::SevenZ => "7z",
            Format::Zip => "zip",
            Format::Tar => "tar",
            Format::TarGz => "tar.gz",
            Format::TarBz2 => "tar.bz2",
            Format::TarXz => "tar.xz",
            Format::TarLz4 => "tar.lz4",
            Format::Gz => "gz",
            Format::Bz2 => "bz2",
            Format::Xz => "xz",
            Format::Lz4 => "lz4",
            Format::TarZst => "tar.zst",
            Format::TarLz => "tar.lz",
            Format::Zst => "zst",
            Format::Lz => "lz",
            Format::Cso => "cso",
            Format::ChdCd | Format::ChdDvd => "chd",
            Format::Rvz => "rvz",
            Format::AutoZip => "zip",
        }
    }
    pub fn supports_password(self) -> bool {
        matches!(self, Format::SevenZ | Format::Zip)
    }
    /// Single-stream formats can only hold one file.
    pub fn single_file(self) -> bool {
        matches!(self, Format::Gz | Format::Bz2 | Format::Xz | Format::Lz4 | Format::Zst | Format::Lz | Format::Cso | Format::ChdCd | Format::ChdDvd | Format::Rvz | Format::AutoZip)
    }
    pub fn is_autocomp(self) -> bool {
        matches!(self, Format::Cso | Format::ChdCd | Format::ChdDvd | Format::Rvz | Format::AutoZip)
    }
    pub fn is_rom_image(self) -> bool {
        matches!(self, Format::Cso | Format::ChdCd | Format::ChdDvd | Format::Rvz)
    }
    pub fn has_levels(self) -> bool {
        !matches!(self, Format::Tar | Format::TarLz4 | Format::Lz4 | Format::TarZst | Format::Zst | Format::Cso | Format::ChdCd | Format::ChdDvd | Format::Rvz | Format::AutoZip)
    }
}

pub const LEVELS: [&str; 6] = ["Store", "Fastest", "Fast", "Normal", "Maximum", "Ultra"];

fn level_num(level: usize) -> u32 {
    [0, 1, 3, 5, 7, 9][level.min(5)]
}

/// Collect (absolute path, archive name, is_dir) for sources, recursively.
fn collect(sources: &[PathBuf]) -> io::Result<Vec<(PathBuf, String, bool)>> {
    fn walk(p: &Path, name: String, out: &mut Vec<(PathBuf, String, bool)>) -> io::Result<()> {
        let md = fs::symlink_metadata(p)?;
        if md.is_dir() {
            out.push((p.to_path_buf(), name.clone(), true));
            let mut kids: Vec<_> = fs::read_dir(p)?.filter_map(|e| e.ok()).collect();
            kids.sort_by_key(|e| e.file_name());
            for k in kids {
                walk(&k.path(), format!("{name}/{}", k.file_name().to_string_lossy()), out)?;
            }
        } else if md.is_file() {
            out.push((p.to_path_buf(), name, false));
        }
        Ok(())
    }
    let mut out = vec![];
    for s in sources {
        let name = s.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "root".into());
        walk(s, name, &mut out)?;
    }
    Ok(out)
}

struct ProgressReader<'a, R> {
    r: R,
    p: &'a Progress,
}
impl<R: Read> Read for ProgressReader<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.p.check()?;
        let n = self.r.read(buf)?;
        self.p.add(n as u64);
        Ok(n)
    }
}

#[cfg(test)]
#[path = "solid_7z_tests.rs"]
mod solid_7z_tests;

/// Keep names and readers together when moving matching files next to one another.
fn write_solid_7z(
    writer: &mut sevenz_rust2::ArchiveWriter<File>,
    files: &[&(PathBuf, String, bool)],
    group_related: bool,
    progress: &Progress,
) -> Res<()> {
    use sevenz_rust2::{ArchiveEntry, SourceReader};
    use std::collections::HashMap;
    use std::hash::{DefaultHasher, Hasher};
    use std::io::SeekFrom;

    let mut first_seen = HashMap::new();
    let mut members = Vec::with_capacity(files.len());
    for (index, (path, name, _)) in files.iter().enumerate() {
        progress.check()?;
        let mut file = File::open(path)?;
        let mut group = index;
        if group_related && files.len() >= 3 && file.metadata()?.len() >= 128 * 1024 {
            // Skip common headers and ignore padding. Two matching interior samples
            // are a hint for ordering only. Every byte still goes to the encoder.
            let mut hash = DefaultHasher::new();
            let mut informative = true;
            for offset in [16 * 1024, 96 * 1024] {
                file.seek(SeekFrom::Start(offset))?;
                let mut bytes = [0u8; 1024];
                file.read_exact(&mut bytes)?;
                if bytes.iter().all(|&b| b == bytes[0]) {
                    informative = false;
                    break;
                }
                hash.write(&bytes);
            }
            file.rewind()?;
            if informative {
                group = *first_seen.entry(hash.finish()).or_insert(index);
            }
        }
        members.push((group, ArchiveEntry::from_path(path, name.clone()), file));
    }
    if !members.is_sorted_by_key(|member| member.0) {
        members.sort_by_key(|member| member.0);
    }
    progress.set_name(&members[0].1.name);
    let (entries, readers) = members.into_iter().map(|(_, entry, file)| {
        (entry, SourceReader::new(ProgressReader { r: file, p: progress }))
    }).unzip();
    writer.push_archive_entries(entries, readers)?;
    Ok(())
}

#[derive(Clone, Copy, Debug)]
pub struct EncryptionOptions { pub zip_legacy: bool, pub encrypt_names: bool }
impl Default for EncryptionOptions { fn default() -> Self { Self { zip_legacy: false, encrypt_names: true } } }
pub fn compress(sources: &[PathBuf], out: &Path, fmt: Format, level: usize, pwd: &str, solid: bool, p: &Progress) -> Res<()> {
    compress_with_options(sources, out, fmt, level, pwd, solid, EncryptionOptions::default(), p)
}
pub fn compress_with_options(sources: &[PathBuf], out: &Path, fmt: Format, level: usize, pwd: &str, solid: bool, encryption: EncryptionOptions, p: &Progress) -> Res<()> {
    if fmt.is_autocomp() && sources.len() != 1 {
        return Err(ArcError::Other(format!("{} compression accepts one input at a time. Turn on separate output for multiple items.", fmt.label())));
    }
    let items = collect(sources)?;
    let total: u64 = items.iter().filter(|i| !i.2).filter_map(|i| fs::metadata(&i.0).ok()).map(|m| m.len()).sum();
    p.total.store(total, Ordering::Relaxed);
    let tmp = out.with_file_name(format!(".{}.part", out.file_name().unwrap().to_string_lossy()));
    let res = compress_to(&items, &tmp, fmt, level, pwd, solid, encryption, p);
    match res {
        Ok(()) => {
            fs::rename(&tmp, out)?;
            Ok(())
        }
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e)
        }
    }
}

fn compress_to(items: &[(PathBuf, String, bool)], out: &Path, fmt: Format, level: usize, pwd: &str, solid: bool, encryption: EncryptionOptions, p: &Progress) -> Res<()> {
    let lv = level_num(if FORCE_LEVELS.load(Ordering::Relaxed) { level } else { level.min(4) });
    match fmt {
        Format::Cso | Format::ChdCd | Format::ChdDvd | Format::Rvz | Format::AutoZip => {
            if items.len() != 1 || items[0].2 {
                return Err(ArcError::Other(format!("{} compression needs one input file.", fmt.label())));
            }
            let input = &items[0].0;
            let format = match fmt {
                Format::Cso => crate::autocomp::Format::Cso,
                Format::ChdCd => crate::autocomp::Format::ChdCd,
                Format::ChdDvd => crate::autocomp::Format::ChdDvd,
                Format::Rvz => crate::autocomp::Format::Rvz,
                Format::AutoZip => crate::autocomp::Format::Zip,
                _ => unreachable!(),
            };
            crate::autocomp::encode(format, input, out, p)?;
        }
        Format::Zip => {
            use zip::write::SimpleFileOptions;
            let mut z = zip::ZipWriter::new(BufWriter::new(File::create(out)?));
            for (path, name, is_dir) in items {
                p.check()?;
                p.set_name(name);
                let mut opts = SimpleFileOptions::default().large_file(true).unix_permissions(if *is_dir { 0o755 } else { 0o644 });
                if let Some(t) = file_mtime(path).and_then(to_zip_time) {
                    opts = opts.last_modified_time(t);
                }
                opts = if lv == 0 {
                    opts.compression_method(zip::CompressionMethod::Stored)
                } else {
                    opts.compression_method(zip::CompressionMethod::Deflated).compression_level(Some(lv as i64))
                };
                if !pwd.is_empty() {
                    use zip::unstable::write::FileOptionsExt;
                    opts = if encryption.zip_legacy { opts.with_deprecated_encryption(pwd.as_bytes())? } else { opts.with_aes_encryption(zip::AesMode::Aes256, pwd) };
                }
                if *is_dir {
                    z.add_directory(format!("{name}/"), opts)?;
                } else {
                    z.start_file(name.as_str(), opts)?;
                    let mut f = File::open(path)?;
                    pcopy(&mut f, &mut z, p)?;
                }
            }
            z.finish()?.flush()?;
        }
        Format::SevenZ => {
            use sevenz_rust2::{encoder_options::*, *};
            let mut w = ArchiveWriter::create(out)?;
            let mut methods: Vec<EncoderConfiguration> = vec![];
            if !pwd.is_empty() {
                methods.push(AesEncoderOptions::new(Password::new(pwd)).into());
                w.set_encrypt_header(encryption.encrypt_names);
            }
            if lv == 0 {
                methods.push(EncoderConfiguration::new(EncoderMethod::COPY));
            } else {
                let chosen=PARALLELISM.load(Ordering::Relaxed) as usize;
                let cpus=std::thread::available_parallelism().map(|n|n.get()).unwrap_or(1);
                let threads=if chosen==0 {cpus.min(2)}else{chosen.min(cpus)}.max(1) as u32;
                methods.push(match METHOD_7Z.load(Ordering::Relaxed) {
                    0=>LzmaOptions::from_level(lv).into(),
                    1=>Lzma2Options::from_level_mt(lv,threads,8<<20).into(),
                    2=>{
                        let mut options=FastLzma2Options::new(if lv==9 {10}else{lv},threads);
                        options.cancellation=p.cancel.clone();
                        options.memory_limit=if FORCE_LEVELS.load(Ordering::Relaxed) {1024<<20}else{512<<20};
                        options.into()
                    },
                    3=>ZstandardOptions::from_level(1).into(),
                    4=>PpmdOptions::from_level(lv.min(6)).into(),
                    5=>Bzip2Options::from_level(lv).into(),
                    _=>return Err(ArcError::Other("Unknown 7z compression method".into())),
                });
            }
            w.set_content_methods(methods);
            let files: Vec<&(PathBuf, String, bool)> = items.iter().filter(|i| !i.2).collect();
            for (path, name, _) in items.iter().filter(|i| i.2) {
                w.push_archive_entry::<File>(ArchiveEntry::from_path(path, name.clone()), None)?;
            }
            if solid && !files.is_empty() {
                write_solid_7z(&mut w, &files, lv > 0 && METHOD_7Z.load(Ordering::Relaxed) == 2, p)?;
            } else {
                for (path, name, _) in files {
                    p.check()?;
                    p.set_name(name);
                    let f = File::open(path)?;
                    w.push_archive_entry(ArchiveEntry::from_path(path, name.clone()), Some(ProgressReader { r: f, p }))?;
                }
            }
            w.finish()?;
        }
        f if f.single_file() => {
            let files: Vec<_> = items.iter().filter(|i| !i.2).collect();
            if files.len() != 1 || items.len() != 1 {
                return Err(ArcError::Other(format!("{} can only compress a single file. Use tar.{} for folders or multiple files.", f.label(), f.ext())));
            }
            let (path, name, _) = files[0];
            p.set_name(name);
            let mut src = File::open(path)?;
            let mut w = stream_encoder(f, BufWriter::new(File::create(out)?), lv, out)?;
            pcopy(&mut src, &mut w, p)?;
            w.finish()?;
        }
        f => {
            let enc = stream_encoder(f, BufWriter::new(File::create(out)?), lv, out)?;
            let mut t = tar::Builder::new(enc);
            t.follow_symlinks(false);
            for (path, name, is_dir) in items {
                p.check()?;
                p.set_name(name);
                if *is_dir {
                    t.append_dir(name, path)?;
                } else {
                    let mut f = File::open(path)?;
                    let md = f.metadata()?;
                    let mut h = tar::Header::new_gnu();
                    h.set_metadata(&md);
                    h.set_size(md.len());
                    let mut pr = ProgressReader { r: &mut f, p };
                    t.append_data(&mut h, name, &mut pr)?;
                }
            }
            t.into_inner()?.finish()?;
        }
    }
    Ok(())
}

/// Writer that can be finished (flushes compressor trailers).
pub trait FinishWrite: Write {
    fn finish(self: Box<Self>) -> io::Result<()>;
}

struct Plain<W: Write>(W);
impl<W: Write> Write for Plain<W> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.0.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}
impl<W: Write> FinishWrite for Plain<W> {
    fn finish(mut self: Box<Self>) -> io::Result<()> {
        self.0.flush()
    }
}
impl<W: Write> FinishWrite for flate2::write::GzEncoder<W> {
    fn finish(self: Box<Self>) -> io::Result<()> {
        flate2::write::GzEncoder::finish(*self)?.flush()
    }
}
impl<W: Write> FinishWrite for bzip2::write::BzEncoder<W> {
    fn finish(self: Box<Self>) -> io::Result<()> {
        bzip2::write::BzEncoder::finish(*self)?.flush()
    }
}
impl<W: Write> FinishWrite for lzma_rust2::XzWriter<W> {
    fn finish(self: Box<Self>) -> io::Result<()> {
        lzma_rust2::XzWriter::finish(*self)?.flush()
    }
}
impl<W: Write> FinishWrite for lz4_flex::frame::FrameEncoder<W> {
    fn finish(self: Box<Self>) -> io::Result<()> {
        lz4_flex::frame::FrameEncoder::finish(*self).map_err(io::Error::other)?.flush()
    }
}

/// Zstandard: ruzstd compresses from a reader, so the stream is staged in a temp file first.
struct ZstdStage<W: Write> {
    tmp: File,
    path: PathBuf,
    out: W,
}
impl<W: Write> Write for ZstdStage<W> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.tmp.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
impl<W: Write> FinishWrite for ZstdStage<W> {
    fn finish(self: Box<Self>) -> io::Result<()> {
        let mut me = *self;
        me.tmp.flush()?;
        me.tmp.seek(io::SeekFrom::Start(0))?;
        ruzstd::encoding::compress(BufReader::new(&me.tmp), &mut me.out, ruzstd::encoding::CompressionLevel::Fastest);
        me.out.flush()?;
        drop(me.tmp);
        let _ = fs::remove_file(&me.path);
        Ok(())
    }
}
impl<W: Write> FinishWrite for lzma_rust2::LzipWriter<W> {
    fn finish(self: Box<Self>) -> io::Result<()> {
        lzma_rust2::LzipWriter::finish(*self)?.flush()
    }
}

/// Split a finished archive into `name.001`, `name.002`, ... of `part` bytes each.
pub fn split_file(path: &Path, part: u64, p: &Progress) -> Res<Vec<PathBuf>> {
    let total = fs::metadata(path)?.len();
    p.total.store(total.max(1), Ordering::Relaxed);
    p.done.store(0, Ordering::Relaxed);
    let mut src = BufReader::new(File::open(path)?);
    let mut out = vec![];
    let mut k = 1;
    let mut left = total;
    while left > 0 || k == 1 {
        let name = format!("{}.{k:03}", path.file_name().unwrap_or_default().to_string_lossy());
        let dst = path.with_file_name(name);
        p.set_name(&dst.file_name().unwrap_or_default().to_string_lossy());
        let mut w = BufWriter::new(File::create(&dst)?);
        let n = left.min(part);
        pcopy(&mut (&mut src).take(n), &mut w, p)?;
        w.flush()?;
        out.push(dst);
        left -= n;
        k += 1;
        if total == 0 {
            break;
        }
    }
    fs::remove_file(path)?;
    Ok(out)
}

fn stream_encoder<W: Write + 'static>(f: Format, w: W, lv: u32, out: &Path) -> Res<Box<dyn FinishWrite>> {
    Ok(match f {
        Format::Tar => Box::new(Plain(w)),
        Format::TarGz | Format::Gz => Box::new(flate2::write::GzEncoder::new(w, flate2::Compression::new(lv.max(1)))),
        Format::TarBz2 | Format::Bz2 => Box::new(bzip2::write::BzEncoder::new(w, bzip2::Compression::new(lv.clamp(1, 9)))),
        Format::TarXz | Format::Xz => {
            let opts = lzma_rust2::XzOptions::with_preset(lv.min(9));
            Box::new(lzma_rust2::XzWriter::new(w, opts).map_err(ArcError::from)?)
        }
        Format::TarLz4 | Format::Lz4 => Box::new(lz4_flex::frame::FrameEncoder::new(w)),
        Format::TarLz | Format::Lz => Box::new(lzma_rust2::LzipWriter::new(w, lzma_rust2::LzipOptions::with_preset(lv.min(9)))),
        Format::TarZst | Format::Zst => {
            let path = out.with_file_name(format!(".{}.zsttmp", out.file_name().unwrap_or_default().to_string_lossy()));
            let tmp = fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&path)?;
            Box::new(ZstdStage { tmp, path, out: w })
        }
        _ => return Err(ArcError::Other("unsupported".into())),
    })
}

/// MD5 of a file, hex.
pub fn md5_file(p: &Path, cancel: &AtomicBool) -> io::Result<String> {
    use md5::{Digest, Md5};
    let mut f = File::open(p)?;
    let mut h = Md5::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(io::Error::other("cancelled"));
        }
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

#[allow(dead_code)]
fn _assert_seek<T: Seek>() {}

// ------------------------------------------------------------------ RAR (extract only, via the `rars` crate)

fn rar_err(e: rars::Error) -> ArcError {
    match e.kind() {
        rars::ErrorKind::PasswordRequired => ArcError::NeedPassword,
        rars::ErrorKind::BadPassword => ArcError::WrongPassword,
        rars::ErrorKind::Cancelled => ArcError::Cancelled,
        _ => ArcError::Other(e.to_string()),
    }
}

fn rar_name(m: &rars::ArchiveMember) -> String {
    let raw = m.decoded_name(None).map(|c| String::from_utf8_lossy(&c).to_string()).unwrap_or_else(|_| m.meta.name_lossy());
    clean(&raw)
}

fn rar_mtime(m: &rars::ArchiveMember) -> Option<i64> {
    m.meta.modification_time()?.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs() as i64)
}

fn rar_open(path: &Path, pwd: &str) -> Res<Vec<rars::Archive>> {
    let pw = if pwd.is_empty() { None } else { Some(pwd.as_bytes()) };
    let mut v = vec![];
    for part in volume_set(path) {
        let f = BufReader::new(File::open(&part)?);
        v.push(rars::ArchiveReader::read_reader_with_options(f, rars::ArchiveReadOptions::with_optional_password(pw)).map_err(rar_err)?);
    }
    Ok(v)
}

/// Logical members of a (possibly multi-volume) RAR set, checking that no part is missing.
fn rar_members(vols: &[rars::Archive], path: &Path) -> Res<Vec<rars::ArchiveMember>> {
    let members: Vec<rars::ArchiveMember> = if vols.len() > 1 { rars::volume_members(vols).map_err(rar_err)? } else { vols[0].members().collect() };
    if members.iter().any(|m| m.meta.is_split_after) || members.first().map(|m| m.meta.is_split_before).unwrap_or(false) {
        let n = vols.len();
        let name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        return Err(ArcError::Other(if n == 1 {
            format!("{name} is one part of a multi-part archive, but the other parts were not found in the same folder.")
        } else {
            format!("This multi-part archive is incomplete: found {n} part(s), but part {} is missing. Put all parts in the same folder.", n + 1)
        }));
    }
    Ok(members)
}

fn rar_list(path: &Path, pwd: &str) -> Res<Vec<Entry>> {
    let vols = rar_open(path, pwd)?;
    let mut seen = HashSet::new();
    let mut v = vec![];
    for m in rar_members(&vols, path)? {
        let name = rar_name(&m);
        if name.is_empty() || !seen.insert(name.clone()) {
            continue;
        }
        v.push(Entry { path: name, is_dir: m.meta.is_directory, size: m.meta.unpacked_size, packed: Some(m.meta.packed_size), mtime: rar_mtime(&m), encrypted: m.meta.is_encrypted });
    }
    Ok(v)
}

/// Writer handed to the RAR decoder: counts progress, honours cancel, sets mtime when done.
struct RarSink<W: Write> {
    inner: W,
    p: *const Progress,
    count: bool,
    path: Option<PathBuf>,
    mtime: Option<i64>,
}
unsafe impl<W: Write> Send for RarSink<W> {}
impl<W: Write> Write for RarSink<W> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        let p = unsafe { &*self.p };
        p.check()?;
        let n = self.inner.write(b)?;
        if self.count {
            p.add(n as u64);
        }
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}
impl<W: Write> Drop for RarSink<W> {
    fn drop(&mut self) {
        let _ = self.inner.flush();
        if let (Some(path), Some(m)) = (&self.path, self.mtime) {
            let _ = filetime::set_file_mtime(path, filetime::FileTime::from_unix_time(m, 0));
        }
    }
}

fn rar_extract(path: &Path, o: &ExtractOpts, p: &Progress) -> Res<()> {
    let vols = rar_open(path, o.pwd)?;
    if vols.len() > 1 {
        return rar_extract_volumes(&vols, path, o, p);
    }
    rar_members(&vols, path)?;
    let a = &vols[0];
    let mut total = 0;
    let mut solid = false;
    for m in a.members() {
        solid |= m.is_solid();
        if !m.meta.is_directory && wanted(&rar_name(&m), o.only) {
            total += m.meta.unpacked_size;
        }
    }
    p.total.store(total, Ordering::Relaxed);
    let pw = if o.pwd.is_empty() { None } else { Some(o.pwd.as_bytes()) };
    let cancel = rars::ReadCancellation::new();
    let pp = p as *const Progress;
    let last: std::cell::RefCell<Option<PathBuf>> = std::cell::RefCell::new(None);
    let opts = rars::ArchiveReadOptions::with_optional_password(pw).with_cancellation(&cancel);
    // In a solid archive every file must still be decoded; unwanted ones go to a sink.
    let discard = |count: bool| -> rars::Result<rars::ExtractionDecision> {
        if solid {
            Ok(rars::ExtractionDecision::Extract(Box::new(RarSink { inner: io::sink(), p: pp, count, path: None, mtime: None })))
        } else {
            Ok(rars::ExtractionDecision::Skip)
        }
    };
    let res = a.extract_with_control(opts, |m| {
        if p.cancel.load(Ordering::Relaxed) {
            cancel.cancel();
        }
        let name = rar_name(m);
        if m.meta.is_redirection {
            return Ok(rars::ExtractionDecision::Skip);
        }
        if m.meta.is_directory {
            if !o.test_only && wanted(&name, o.only) {
                if let Some(t) = target(o, &name) {
                    fs::create_dir_all(t)?;
                }
            }
            return Ok(rars::ExtractionDecision::Skip);
        }
        if name.is_empty() || !wanted(&name, o.only) {
            return discard(false);
        }
        p.set_name(&name);
        if o.test_only {
            return Ok(rars::ExtractionDecision::Extract(Box::new(RarSink { inner: io::sink(), p: pp, count: true, path: None, mtime: None })));
        }
        let Some(t) = target(o, &name) else { return discard(false) };
        if let Some(parent) = t.parent() {
            fs::create_dir_all(parent)?;
        }
        let Some(t) = resolve_conflict(t, o.overwrite) else { return discard(true) };
        let f = File::create(&t)?;
        *last.borrow_mut() = Some(t.clone());
        Ok(rars::ExtractionDecision::Extract(Box::new(RarSink { inner: BufWriter::with_capacity(256 * 1024, f), p: pp, count: true, path: Some(t), mtime: rar_mtime(m) })))
    });
    match res {
        Ok(_) => Ok(()),
        Err(e) => {
            // the member being written when the error hit is incomplete
            if let Some(t) = last.borrow().as_ref() {
                if !o.test_only {
                    let _ = fs::remove_file(t);
                }
            }
            if p.cancel.load(Ordering::Relaxed) {
                Err(ArcError::Cancelled)
            } else {
                let err = rar_err(e);
                if let ArcError::Other(m) = &err {
                    if !o.pwd.is_empty() && (m.to_lowercase().contains("checksum") || m.to_lowercase().contains("crc")) {
                        return Err(ArcError::WrongPassword);
                    }
                }
                Err(err)
            }
        }
    }
}

/// Multi-volume RAR: the decoder walks every part; unwanted files go to a sink.
fn rar_extract_volumes(vols: &[rars::Archive], path: &Path, o: &ExtractOpts, p: &Progress) -> Res<()> {
    let members = rar_members(vols, path)?;
    let total: u64 = members.iter().filter(|m| !m.meta.is_directory && wanted(&rar_name(m), o.only)).map(|m| m.meta.unpacked_size).sum();
    p.total.store(total, Ordering::Relaxed);
    let pw = if o.pwd.is_empty() { None } else { Some(o.pwd.as_bytes()) };
    let cancel = rars::ReadCancellation::new();
    let pp = p as *const Progress;
    let last: std::cell::RefCell<Option<PathBuf>> = std::cell::RefCell::new(None);
    let opts = rars::ArchiveReadOptions::with_optional_password(pw).with_cancellation(&cancel);
    let sink = |count: bool| -> Box<dyn Write> { Box::new(RarSink { inner: io::sink(), p: pp, count, path: None, mtime: None }) };
    let res = rars::extract_volumes_to_with_options(vols, opts, |meta| {
        if p.cancel.load(Ordering::Relaxed) {
            cancel.cancel();
        }
        let name = clean(&meta.name_lossy());
        if meta.is_directory {
            if !o.test_only && wanted(&name, o.only) {
                if let Some(t) = target(o, &name) {
                    fs::create_dir_all(t)?;
                }
            }
            return Ok(sink(false));
        }
        if name.is_empty() || !wanted(&name, o.only) {
            return Ok(sink(false));
        }
        p.set_name(&name);
        if o.test_only {
            return Ok(sink(true));
        }
        let Some(t) = target(o, &name) else { return Ok(sink(false)) };
        if let Some(parent) = t.parent() {
            fs::create_dir_all(parent)?;
        }
        let Some(t) = resolve_conflict(t, o.overwrite) else { return Ok(sink(true)) };
        let f = File::create(&t)?;
        *last.borrow_mut() = Some(t.clone());
        let mt = meta.file_time.map(|_| ()).and_then(|_| members.iter().find(|m| rar_name(m) == name).and_then(rar_mtime));
        Ok(Box::new(RarSink { inner: BufWriter::with_capacity(256 * 1024, f), p: pp, count: true, path: Some(t), mtime: mt }))
    });
    match res {
        Ok(()) => Ok(()),
        Err(e) => {
            if let Some(t) = last.borrow().as_ref() {
                if !o.test_only {
                    let _ = fs::remove_file(t);
                }
            }
            if p.cancel.load(Ordering::Relaxed) {
                Err(ArcError::Cancelled)
            } else {
                let err = rar_err(e);
                if let ArcError::Other(m) = &err {
                    if !o.pwd.is_empty() && (m.to_lowercase().contains("checksum") || m.to_lowercase().contains("crc")) {
                        return Err(ArcError::WrongPassword);
                    }
                }
                Err(err)
            }
        }
    }
}

// ------------------------------------------------------------------ multi-part / split archives

/// "name.7z.003" -> ("name.7z", 3). Requires a 3+ digit numeric extension.
fn numeric_split(n: &str) -> Option<(String, u32)> {
    let (stem, ext) = n.rsplit_once('.')?;
    if ext.len() >= 3 && ext.chars().all(|c| c.is_ascii_digit()) && !stem.is_empty() {
        Some((stem.to_string(), ext.parse().ok()?))
    } else {
        None
    }
}

/// Old-style RAR volume extension: .r00 … .r99, .s00 …
fn is_old_rar_volume(n: &str) -> bool {
    let Some((_, ext)) = n.rsplit_once('.') else { return false };
    let b = ext.as_bytes();
    b.len() == 3 && (b[0] == b'r' || b[0] == b's') && b[1].is_ascii_digit() && b[2].is_ascii_digit()
}

/// "name.part03.rar" -> ("name", 3, 2 digits, ".rar" as written)
fn rar_part(n: &str) -> Option<(String, u32, usize, String)> {
    let lower = n.to_lowercase();
    if !lower.ends_with(".rar") {
        return None;
    }
    let ext = n[n.len() - 4..].to_string();
    let body = &n[..n.len() - 4];
    let i = body.to_lowercase().rfind(".part")?;
    let digits = &body[i + 5..];
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some((body[..i].to_string(), digits.parse().ok()?, digits.len(), ext))
}

fn sibling_ci(dir: &Path, name: &str) -> Option<PathBuf> {
    let p = dir.join(name);
    if p.exists() {
        return Some(p);
    }
    for alt in [name.to_lowercase(), name.to_uppercase()] {
        let q = dir.join(&alt);
        if q.exists() {
            return Some(q);
        }
    }
    None
}

/// Every part of the multi-part set that `path` belongs to, first part first.
/// A normal archive returns just itself.
pub fn volume_set(path: &Path) -> Vec<PathBuf> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let lower = name.to_lowercase();
    let mut out = vec![];
    if crate::splitzip::is_part(&name) || (lower.ends_with(".zip") && crate::splitzip::has_parts(path)) {
        return crate::splitzip::parts(path).unwrap_or_else(|_| vec![path.to_path_buf()]);
    }
    if let Some((base, _, width, ext)) = rar_part(&name) {
        // new style: name.part1.rar, name.part2.rar … (try the same zero padding)
        for k in 1.. {
            match sibling_ci(dir, &format!("{base}.part{k:0width$}{ext}")) {
                Some(p) => out.push(p),
                None => break,
            }
        }
    } else if lower.ends_with(".rar") || is_old_rar_volume(&lower) {
        // old style: name.rar, name.r00, name.r01 … name.r99, name.s00 …
        let base = &name[..name.len() - 4];
        let Some(first) = sibling_ci(dir, &format!("{base}.rar")) else { return vec![path.to_path_buf()] };
        out.push(first);
        'outer: for letter in ['r', 's', 't', 'u', 'v'] {
            for k in 0..100 {
                match sibling_ci(dir, &format!("{base}.{letter}{k:02}")) {
                    Some(p) => out.push(p),
                    None => break 'outer,
                }
            }
        }
    } else if let Some((stem, _)) = numeric_split(&name) {
        let width = name.len() - stem.len() - 1;
        for k in 1.. {
            match sibling_ci(dir, &format!("{stem}.{k:0width$}")) {
                Some(p) => out.push(p),
                None => break,
            }
        }
    }
    if out.is_empty() {
        out.push(path.to_path_buf());
    }
    out
}

/// The first part of a multi-part set (or the file itself).
pub fn first_volume(path: &Path) -> PathBuf {
    volume_set(path).into_iter().next().unwrap_or_else(|| path.to_path_buf())
}

/// Numeric split sets must start at .001 and have no gaps.
fn check_parts(path: &Path) -> Res<()> {
    let name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    if let Some((_, k)) = numeric_split(&name) {
        if k != 1 || !path.exists() {
            return Err(ArcError::Other(format!("The first part ({}.001) of this split archive was not found.", numeric_split(&name).map(|x| x.0).unwrap_or_default())));
        }
    }
    if let Some((_, k, _, _)) = rar_part(&name) {
        if k != 1 && volume_set(path).len() <= 1 {
            return Err(ArcError::Other("The first part of this multi-part RAR archive was not found.".into()));
        }
    }
    Ok(())
}

/// Several files read back-to-back as one seekable stream.
pub struct Joined {
    parts: Vec<(File, u64, u64)>, // file, start offset, length
    pos: u64,
    len: u64,
    physical_len: u64,
    appended: Vec<u8>,
}

impl Joined {
    pub fn open(paths: &[PathBuf]) -> io::Result<Self> {
        let mut parts = vec![];
        let mut off = 0;
        for p in paths {
            let f = File::open(p)?;
            let l = f.metadata()?.len();
            parts.push((f, off, l));
            off += l;
        }
        Ok(Joined { parts, pos: 0, len: off, physical_len: off, appended: vec![] })
    }
}

impl Read for Joined {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.len || buf.is_empty() {
            return Ok(0);
        }
        if self.pos >= self.physical_len {
            let at=(self.pos-self.physical_len) as usize; let n=buf.len().min(self.appended.len().saturating_sub(at));
            buf[..n].copy_from_slice(&self.appended[at..at+n]);self.pos+=n as u64;return Ok(n);
        }
        let i = match self.parts.binary_search_by(|(_, s, l)| {
            if self.pos < *s {
                std::cmp::Ordering::Greater
            } else if self.pos >= s + l {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Equal
            }
        }) {
            Ok(i) => i,
            Err(_) => return Ok(0),
        };
        let (f, s, l) = &mut self.parts[i];
        let off = self.pos - *s;
        f.seek(io::SeekFrom::Start(off))?;
        let want = (buf.len() as u64).min(*l - off) as usize;
        let n = f.read(&mut buf[..want])?;
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for Joined {
    fn seek(&mut self, to: io::SeekFrom) -> io::Result<u64> {
        let np = match to {
            io::SeekFrom::Start(x) => x as i128,
            io::SeekFrom::End(x) => self.len as i128 + x as i128,
            io::SeekFrom::Current(x) => self.pos as i128 + x as i128,
        };
        if np < 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "seek before start"));
        }
        self.pos = np as u64;
        Ok(self.pos)
    }
}

/// Open an archive for reading, joining numbered split parts (.001, .002 …) transparently.
pub fn open_src(path: &Path) -> io::Result<Joined> {
    let name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    if crate::splitzip::is_part(&name) || name.to_ascii_lowercase().ends_with(".zip") {
        let paths = crate::splitzip::parts(path)?;
        let mut joined = Joined::open(&paths)?;
        let offsets: Vec<u64> = joined.parts.iter().map(|(_,offset,_)| *offset).collect();
        joined.appended = crate::splitzip::normalize(&mut joined, &offsets)?;
        joined.len=joined.physical_len.checked_add(joined.appended.len() as u64).ok_or_else(||io::Error::other("ZIP size overflow"))?;
        joined.seek(io::SeekFrom::Start(0))?;
        return Ok(joined);
    }
    if numeric_split(&name).is_some() {
        Joined::open(&volume_set(path))
    } else {
        Joined::open(&[path.to_path_buf()])
    }
}

/// Total size of an archive including all of its parts.
pub fn src_len(path: &Path) -> u64 {
    volume_set(path).iter().filter_map(|p| fs::metadata(p).ok()).map(|m| m.len()).sum()
}

/// For split archives, a decode error usually means a part is missing or damaged — say so.
fn parts_hint(first: &Path, e: ArcError) -> ArcError {
    let name = first.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    match e {
        ArcError::Other(m) if numeric_split(&name).is_some() => {
            let n = volume_set(first).len();
            ArcError::Other(format!("{m}\n\nThis archive is split into parts and {n} were found ({} … .{:03}). If the set has more parts, copy them into the same folder.", name, n))
        }
        other => other,
    }
}

#[cfg(test)]
mod charset_tests {
    #[test]
    fn decodes_legacy_names() {
        assert_eq!(super::decode_name(&[0x83, 0x65, 0x83, 0x58, 0x83, 0x67], 1), "テスト");
        assert_eq!(super::decode_name(&[0xCF, 0xF0, 0xE8, 0xE2, 0xE5, 0xF2], 5), "Привет");
    }
}

pub static METHOD_7Z: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(1);
pub static PARALLELISM: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

pub static FORCE_LEVELS: AtomicBool = AtomicBool::new(false);
/// Read one small entry without writing it to shared storage. Always bound actual output.
pub fn read_small_entry(path: &Path, kind: Kind, name: &str, pwd: &str, limit: u64) -> Res<Vec<u8>> {
    let read = |r: &mut dyn Read| -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        r.take(limit+1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > limit { return Err(io::Error::other("Preview exceeds size limit")); }
        Ok(bytes)
    };
    match kind {
        Kind::Zip => {
            let mut z = zip::ZipArchive::new(BufReader::new(open_src(path)?))?;
            for i in 0..z.len() {
                let f = z.by_index_raw(i)?;
                if clean(&zname(&f)) != name { continue; }
                if f.size() > limit || f.is_dir() { return Err(ArcError::Other("Preview exceeds size limit".into())); }
                let encrypted = f.encrypted(); drop(f);
                let mut f = if encrypted { z.by_index_decrypt(i, pwd.as_bytes())? } else { z.by_index(i)? };
                return Ok(read(&mut f)?);
            }
        }
        Kind::SevenZ => {
            let pw = if pwd.is_empty() { sevenz_rust2::Password::empty() } else { sevenz_rust2::Password::new(pwd) };
            let mut z = sevenz_rust2::ArchiveReader::new(BufReader::new(open_src(path)?), pw)?;
            let mut result = None;
            z.for_each_entries(|e, r| {
                if clean(&e.name) == name && !e.is_directory && e.size <= limit { result = Some(read(r)); return Ok(false); }
                io::copy(r, &mut io::sink())?;
                Ok(true)
            })?;
            if let Some(result) = result { return Ok(result?); }
        }
        k if k.is_tar() => {
            let stream = decoder(k, Box::new(BufReader::new(open_src(path)?)))?;
            let mut tar = tar::Archive::new(stream);
            for entry in tar.entries()? {
                let mut entry = entry?;
                if clean(&entry.path()?.to_string_lossy()) == name && entry.header().entry_type().is_file() { return Ok(read(&mut entry)?); }
            }
        }
        _ => return Err(ArcError::Other("No in-memory preview for this archive type".into())),
    }
    Err(ArcError::Other("Archive entry not found".into()))
}
