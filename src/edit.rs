//! Changing existing archives: add files, delete entries, rename entries.
//! ZIP entries are copied without recompressing; tar/7z archives are rebuilt.
use crate::archive::{self, ArcError, ExtractOpts, Format, Kind, Overwrite, Progress, Res};
use std::fs;
use std::io::{self, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};

pub enum Edit {
    /// Add files/folders into the archive folder `into` ("" = root).
    Add { srcs: Vec<PathBuf>, into: String },
    /// Delete entries (and everything below folders).
    Delete(Vec<String>),
    /// Rename an entry (or folder) to a new name in the same folder.
    Rename { from: String, to: String },
}

fn rebuild_format(k: Kind) -> Option<Format> {
    Some(match k {
        Kind::SevenZ => Format::SevenZ,
        Kind::Tar => Format::Tar,
        Kind::TarGz => Format::TarGz,
        Kind::TarBz2 => Format::TarBz2,
        Kind::TarXz => Format::TarXz,
        Kind::TarZst => Format::TarZst,
        Kind::TarLz4 => Format::TarLz4,
        Kind::TarLz => Format::TarLz,
        _ => return None,
    })
}

/// Whether ArchBox can change this archive.
pub fn editable(path: &Path, k: Kind) -> bool {
    if archive::volume_set(path).len() > 1 {
        return false;
    }
    k == Kind::Zip || rebuild_format(k).is_some()
}

fn under(p: &str, base: &str) -> bool {
    p == base || p.starts_with(&format!("{base}/"))
}

fn renamed(p: &str, from: &str, to: &str) -> Option<String> {
    if !under(p, from) {
        return None;
    }
    let parent = from.rsplit_once('/').map(|x| x.0).unwrap_or("");
    let new_base = if parent.is_empty() { to.to_string() } else { format!("{parent}/{to}") };
    Some(format!("{new_base}{}", &p[from.len()..]))
}

pub fn apply(path: &Path, kind: Kind, pwd: &str, edit: &Edit, p: &Progress) -> Res<String> {
    if !editable(path, kind) {
        return Err(ArcError::Other(format!("{} archives can't be changed (only ZIP, 7z and tar archives)", kind.name())));
    }
    if let Edit::Rename { to, .. } = edit {
        if to.is_empty() || to.contains('/') {
            return Err(ArcError::Other("Invalid name".into()));
        }
    }
    let tmp = path.with_file_name(format!(".{}.edit", path.file_name().unwrap_or_default().to_string_lossy()));
    let r = if kind == Kind::Zip { edit_zip(path, &tmp, pwd, edit, p) } else { rebuild(path, &tmp, kind, pwd, edit, p) };
    match r {
        Ok(()) => {
            fs::rename(&tmp, path)?;
            Ok(match edit {
                Edit::Add { srcs, .. } => format!("{} item(s) added to the archive", srcs.len()),
                Edit::Delete(v) => format!("{} item(s) deleted from the archive", v.len()),
                Edit::Rename { .. } => "Renamed".into(),
            })
        }
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e)
        }
    }
}

fn walk_sources(srcs: &[PathBuf], into: &str) -> io::Result<Vec<(PathBuf, String, bool)>> {
    fn rec(p: &Path, name: String, out: &mut Vec<(PathBuf, String, bool)>) -> io::Result<()> {
        let md = fs::symlink_metadata(p)?;
        if md.is_dir() {
            out.push((p.to_path_buf(), name.clone(), true));
            let mut kids: Vec<_> = fs::read_dir(p)?.filter_map(|e| e.ok()).collect();
            kids.sort_by_key(|e| e.file_name());
            for k in kids {
                rec(&k.path(), format!("{name}/{}", k.file_name().to_string_lossy()), out)?;
            }
        } else if md.is_file() {
            out.push((p.to_path_buf(), name, false));
        }
        Ok(())
    }
    let mut out = vec![];
    for s in srcs {
        let n = s.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
        rec(s, if into.is_empty() { n } else { format!("{into}/{n}") }, &mut out)?;
    }
    Ok(out)
}

fn edit_zip(path: &Path, tmp: &Path, pwd: &str, edit: &Edit, p: &Progress) -> Res<()> {
    use zip::write::SimpleFileOptions;
    let mut z = zip::ZipArchive::new(BufReader::new(fs::File::open(path)?))?;
    let mut w = zip::ZipWriter::new(BufWriter::new(fs::File::create(tmp)?));
    let adds = match edit {
        Edit::Add { srcs, into } => walk_sources(srcs, into)?,
        _ => vec![],
    };
    let replaced: std::collections::HashSet<String> = adds.iter().map(|a| a.1.clone()).collect();
    for i in 0..z.len() {
        p.check()?;
        let f = z.by_index_raw(i)?;
        let raw_name = f.name().map(|s| s.to_string()).unwrap_or_default();
        let clean = archive::clean_path(&raw_name);
        match edit {
            Edit::Delete(v) if v.iter().any(|d| under(&clean, d)) => continue,
            Edit::Add { .. } if replaced.contains(&clean) => continue,
            Edit::Rename { from, to } => {
                if let Some(n) = renamed(&clean, from, to) {
                    let n = if raw_name.ends_with('/') { format!("{n}/") } else { n };
                    w.raw_copy_file_rename(f, n)?;
                    continue;
                }
                w.raw_copy_file(f)?;
            }
            _ => w.raw_copy_file(f)?,
        }
    }
    let total: u64 = adds.iter().filter(|a| !a.2).filter_map(|a| fs::metadata(&a.0).ok()).map(|m| m.len()).sum();
    p.total.store(total.max(1), std::sync::atomic::Ordering::Relaxed);
    for (src, name, is_dir) in &adds {
        p.check()?;
        p.set_name(name);
        let mut o = SimpleFileOptions::default().large_file(true).compression_method(zip::CompressionMethod::Deflated);
        if !pwd.is_empty() {
            o = o.with_aes_encryption(zip::AesMode::Aes256, pwd);
        }
        if *is_dir {
            w.add_directory(format!("{name}/"), o)?;
        } else {
            w.start_file(name.as_str(), o)?;
            archive::pcopy(&mut fs::File::open(src)?, &mut w, p)?;
        }
    }
    w.finish()?.flush()?;
    Ok(())
}

/// tar / 7z: extract everything, change the folder, compress it again.
fn rebuild(path: &Path, tmp: &Path, kind: Kind, pwd: &str, edit: &Edit, p: &Progress) -> Res<()> {
    let fmt = rebuild_format(kind).ok_or_else(|| ArcError::Other("not editable".into()))?;
    let work = path.with_file_name(format!(".{}.work", path.file_name().unwrap_or_default().to_string_lossy()));
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work)?;
    let res = (|| -> Res<()> {
        p.set_name("Reading archive");
        archive::extract(path, kind, &ExtractOpts { dest: &work, pwd, only: None, strip: "", overwrite: Overwrite::Replace, test_only: false }, p)?;
        match edit {
            Edit::Delete(v) => {
                for d in v {
                    if let Some(rel) = safe(d) {
                        let _ = crate::ops::remove_any(&work.join(rel));
                    }
                }
            }
            Edit::Rename { from, to } => {
                let src = work.join(safe(from).ok_or_else(|| ArcError::Other("bad path".into()))?);
                let dst = src.with_file_name(to);
                if dst.exists() {
                    return Err(ArcError::Other(format!("\"{to}\" already exists in the archive")));
                }
                fs::rename(src, dst)?;
            }
            Edit::Add { srcs, into } => {
                let dest = match safe(into) {
                    Some(r) => work.join(r),
                    None => work.clone(),
                };
                fs::create_dir_all(&dest)?;
                for s in srcs {
                    let t = dest.join(s.file_name().unwrap_or_default());
                    if t.exists() {
                        crate::ops::remove_any(&t)?;
                    }
                    crate::ops::copy_tree(s, &t, p)?;
                }
            }
        }
        let mut kids: Vec<PathBuf> = fs::read_dir(&work)?.filter_map(|e| e.ok()).map(|e| e.path()).collect();
        kids.sort();
        if kids.is_empty() {
            return Err(ArcError::Other("The archive would be empty".into()));
        }
        p.done.store(0, std::sync::atomic::Ordering::Relaxed);
        p.set_name("Writing archive");
        archive::compress(&kids, tmp, fmt, 3, if fmt == Format::SevenZ { pwd } else { "" }, true, p)
    })();
    let _ = fs::remove_dir_all(&work);
    res
}

fn safe(p: &str) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for c in p.split('/') {
        match c {
            "" | "." => {}
            ".." => return None,
            c => out.push(c),
        }
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_zip_and_7z() {
        let base = std::env::temp_dir().join("archbox-edit");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("src/d")).unwrap();
        fs::write(base.join("src/a.txt"), "aaa").unwrap();
        fs::write(base.join("src/d/b.txt"), "bbb").unwrap();
        fs::write(base.join("new.txt"), "new").unwrap();
        for fmt in [Format::Zip, Format::SevenZ, Format::TarGz] {
            let out = base.join(format!("t.{}", fmt.ext()));
            archive::compress(&[base.join("src")], &out, fmt, 3, "", true, &Progress::default()).unwrap();
            let k = archive::detect(&out).unwrap();
            let p = Progress::default();
            apply(&out, k, "", &Edit::Add { srcs: vec![base.join("new.txt")], into: "src/d".into() }, &p).unwrap();
            apply(&out, k, "", &Edit::Delete(vec!["src/a.txt".into()]), &p).unwrap();
            apply(&out, k, "", &Edit::Rename { from: "src/d".into(), to: "e".into() }, &p).unwrap();
            let names: Vec<String> = archive::list(&out, k, "").unwrap().into_iter().filter(|e| !e.is_dir).map(|e| e.path).collect();
            let mut names = names;
            names.sort();
            assert_eq!(names, vec!["src/e/b.txt", "src/e/new.txt"], "{fmt:?}");
        }
    }
}
