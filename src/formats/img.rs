//! Raw disk images: MBR / GPT partitions with FAT12/16/32 or NTFS file systems.
//! Partitions with other file systems are offered as raw .img files.
use super::*;

pub fn fs_kind(b: &[u8]) -> Option<&'static str> {
    if b.len() < 512 {
        return None;
    }
    if &b[3..11] == b"NTFS    " {
        return Some("NTFS");
    }
    if &b[3..11] == b"EXFAT   " {
        return Some("exFAT");
    }
    let sig = b[510] == 0x55 && b[511] == 0xAA;
    if sig && (&b[0x36..0x39] == b"FAT" || &b[0x52..0x57] == b"FAT32") {
        return Some(if &b[0x52..0x57] == b"FAT32" { "FAT32" } else { "FAT" });
    }
    None
}

pub fn looks_like_image(b: &[u8]) -> bool {
    if fs_kind(b).is_some() {
        return true;
    }
    if b.len() >= 520 && &b[512..520] == b"EFI PART" {
        return true;
    }
    if b.len() >= 512 && b[510] == 0x55 && b[511] == 0xAA {
        // a plausible MBR: some partition with a known type and a non-zero start
        return (0..4).any(|i| {
            let e = &b[446 + i * 16..462 + i * 16];
            (e[0] == 0 || e[0] == 0x80) && e[4] != 0 && le32(e, 8) > 0 && le32(e, 12) > 0
        });
    }
    false
}

struct Part {
    start: u64,
    len: u64,
    label: String,
}

fn partitions<R: Read + Seek>(f: &mut R, total: u64) -> Res<Vec<Part>> {
    let mbr = read_at(f, 0, 512)?;
    let mut out = vec![];
    // GPT (512- or 4096-byte sectors)
    for ss in [512u64, 4096] {
        if total < ss * 2 {
            continue;
        }
        let h = read_at(f, ss, 92)?;
        if &h[0..8] != b"EFI PART" {
            continue;
        }
        let lba = le64(&h, 72);
        let n = le32(&h, 80).min(1024) as usize;
        let esz = le32(&h, 84) as usize;
        let tab = read_at(f, lba * ss, n * esz)?;
        for i in 0..n {
            let e = &tab[i * esz..(i + 1) * esz];
            if e[0..16].iter().all(|&x| x == 0) {
                continue;
            }
            let (first, last) = (le64(e, 32), le64(e, 40));
            if last < first {
                continue;
            }
            let name = utf16le(&e[56..128.min(esz)]);
            out.push(Part { start: first * ss, len: (last - first + 1) * ss, label: name });
        }
        return Ok(out);
    }
    if mbr[510] != 0x55 || mbr[511] != 0xAA {
        return Ok(out);
    }
    let mut ext_base = 0u64;
    for i in 0..4 {
        let e = &mbr[446 + i * 16..462 + i * 16];
        let (ty, start, len) = (e[4], le32(e, 8) as u64, le32(e, 12) as u64);
        if ty == 0 || len == 0 {
            continue;
        }
        if matches!(ty, 0x05 | 0x0F | 0x85) {
            ext_base = start;
            continue;
        }
        out.push(Part { start: start * 512, len: len * 512, label: format!("type {ty:02X}") });
    }
    // logical partitions in the extended partition chain
    let mut ebr = ext_base;
    let mut guard = 0;
    while ebr != 0 && guard < 128 {
        guard += 1;
        let b = read_at(f, ebr * 512, 512)?;
        if b[510] != 0x55 || b[511] != 0xAA {
            break;
        }
        let e = &b[446..462];
        if e[4] != 0 && le32(e, 12) > 0 {
            out.push(Part { start: (ebr + le32(e, 8) as u64) * 512, len: le32(e, 12) as u64 * 512, label: format!("type {:02X}", e[4]) });
        }
        let n = &b[462..478];
        ebr = if n[4] == 0 { 0 } else { ext_base + le32(n, 8) as u64 };
    }
    Ok(out)
}

/// Walk a disk image (or one partition of it) of `len` bytes.
pub fn walk<R: Read + Seek>(f: &mut R, len: u64, prefix: &str, want: &dyn Fn(&Entry) -> bool, visit: &mut Visit) -> Res<()> {
    let head = read_at(f, 0, 4096.min(len as usize))?;
    if let Some(k) = fs_kind(&head) {
        return walk_fs(&mut Sub::new(&mut *f, 0, len), k, prefix, want, visit);
    }
    let parts = partitions(f, len)?;
    if parts.is_empty() {
        return Err(bad("No FAT or NTFS file system or partition table found in this image"));
    }
    for (k, p) in parts.iter().enumerate() {
        let mut sub = Sub::new(&mut *f, p.start, p.len.min(len.saturating_sub(p.start)));
        let first = read_at(&mut sub, 0, 512).unwrap_or_default();
        let label = if p.label.is_empty() { String::new() } else { format!(" {}", p.label) };
        match fs_kind(&first) {
            Some(fs) if fs != "exFAT" => {
                let dir = join(prefix, &format!("{} -{label} ({fs})", k + 1));
                visit(&dir_entry(dir.clone(), None), None)?;
                walk_fs(&mut sub, fs, &dir, want, visit)?;
            }
            fs => {
                let e = file_entry(join(prefix, &format!("{} -{label}{}.img", k + 1, fs.map(|x| format!(" ({x})")).unwrap_or_default())), sub.len, None, None);
                let l = sub.len;
                emit(&e, want, visit, || Ok(Box::new(Sub::new(&mut sub, 0, l)) as Box<dyn Read + '_>))?;
            }
        }
    }
    Ok(())
}

fn walk_fs<R: Read + Seek>(f: &mut R, kind: &str, prefix: &str, want: &dyn Fn(&Entry) -> bool, visit: &mut Visit) -> Res<()> {
    if kind == "NTFS" {
        walk_ntfs(f, prefix, want, visit)
    } else {
        walk_fat(f, prefix, want, visit)
    }
}

/// fatfs needs Write; the image is opened read-only and writes are dropped.
struct Ro<'a, R>(&'a mut R);
impl<R: Read> Read for Ro<'_, R> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.0.read(b)
    }
}
impl<R> io::Write for Ro<'_, R> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
impl<R: Seek> Seek for Ro<'_, R> {
    fn seek(&mut self, p: SeekFrom) -> io::Result<u64> {
        self.0.seek(p)
    }
}

fn walk_fat<R: Read + Seek>(f: &mut R, prefix: &str, want: &dyn Fn(&Entry) -> bool, visit: &mut Visit) -> Res<()> {
    f.seek(SeekFrom::Start(0))?;
    let fs = fatfs::FileSystem::new(Ro(f), fatfs::FsOptions::new().update_accessed_date(false))?;
    fn rec<T: fatfs::ReadWriteSeek>(d: fatfs::Dir<T>, prefix: &str, depth: u32, want: &dyn Fn(&Entry) -> bool, visit: &mut Visit) -> Res<()> {
        if depth > 64 {
            return Ok(());
        }
        for e in d.iter() {
            let e = e?;
            let name = e.file_name();
            if name == "." || name == ".." {
                continue;
            }
            let m = e.modified();
            let mtime = Some(crate::archive::unix_from_civil(m.date.year as i64, m.date.month as i64, m.date.day as i64, m.time.hour as i64, m.time.min as i64, m.time.sec as i64));
            let path = join(prefix, &name);
            if e.is_dir() {
                visit(&dir_entry(path.clone(), mtime), None)?;
                rec(e.to_dir(), &path, depth + 1, want, visit)?;
            } else {
                let ent = file_entry(path, e.len(), None, mtime);
                if want(&ent) {
                    let mut file = e.to_file();
                    visit(&ent, Some(&mut file))?;
                } else {
                    visit(&ent, None)?;
                }
            }
        }
        Ok(())
    }
    rec(fs.root_dir(), prefix, 0, want, visit)
}

fn nerr(e: ntfs::NtfsError) -> ArcError {
    bad(format!("NTFS: {e}"))
}

fn walk_ntfs<R: Read + Seek>(f: &mut R, prefix: &str, want: &dyn Fn(&Entry) -> bool, visit: &mut Visit) -> Res<()> {
    f.seek(SeekFrom::Start(0))?;
    let mut ntfs = ntfs::Ntfs::new(f).map_err(nerr)?;
    let _ = ntfs.read_upcase_table(f);
    let root = ntfs.root_directory(f).map_err(nerr)?;
    let mut seen = std::collections::HashSet::new();
    fn rec<R: Read + Seek>(ntfs: &ntfs::Ntfs, dir: &ntfs::NtfsFile, f: &mut R, prefix: &str, depth: u32, seen: &mut std::collections::HashSet<u64>, want: &dyn Fn(&Entry) -> bool, visit: &mut Visit) -> Res<()> {
        if depth > 64 || !seen.insert(dir.file_record_number()) {
            return Ok(());
        }
        let index = dir.directory_index(f).map_err(nerr)?;
        let mut it = index.entries();
        let mut kids = vec![];
        while let Some(ent) = it.next(f) {
            let ent = ent.map_err(nerr)?;
            let Some(key) = ent.key() else { continue };
            let key = key.map_err(nerr)?;
            if key.namespace() == ntfs::structured_values::NtfsFileNamespace::Dos {
                continue;
            }
            let name = key.name().to_string_lossy();
            if name == "." || (depth == 0 && name.starts_with('$')) {
                continue;
            }
            kids.push((name, ent.file_reference(), key.is_directory(), filetime(key.modification_time().nt_timestamp())));
        }
        for (name, fref, is_dir, mtime) in kids {
            let path = join(prefix, &name);
            let file = fref.to_file(ntfs, f).map_err(nerr)?;
            if is_dir {
                visit(&dir_entry(path.clone(), mtime), None)?;
                rec(ntfs, &file, f, &path, depth + 1, seen, want, visit)?;
                continue;
            }
            let Some(item) = file.data(f, "") else {
                visit(&file_entry(path, 0, None, mtime), None)?;
                continue;
            };
            let item = item.map_err(nerr)?;
            let attr = item.to_attribute().map_err(nerr)?;
            let e = file_entry(path, attr.value_length(), None, mtime);
            if want(&e) {
                let value = attr.value(f).map_err(nerr)?;
                let mut r = value.attach(f);
                visit(&e, Some(&mut r))?;
            } else {
                visit(&e, None)?;
            }
        }
        Ok(())
    }
    rec(&ntfs, &root, f, prefix, 0, &mut seen, want, visit)
}
