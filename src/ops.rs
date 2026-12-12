//! Filesystem operations with progress + cancel.
use crate::archive::{pcopy, unique_path, Progress};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::atomic::AtomicU64;

static STAGE_SEQ: AtomicU64 = AtomicU64::new(0);

pub fn tree_size(p: &Path, prog: Option<&Progress>) -> (u64, u64, u64) {
    // (bytes, files, folders)
    let mut acc = (0, 0, 0);
    fn walk(p: &Path, acc: &mut (u64, u64, u64), prog: Option<&Progress>) {
        if let Some(pr) = prog {
            if pr.cancel.load(Ordering::Relaxed) {
                return;
            }
        }
        let Ok(md) = fs::symlink_metadata(p) else { return };
        if md.is_dir() {
            acc.2 += 1;
            if let Ok(rd) = fs::read_dir(p) {
                for e in rd.flatten() {
                    walk(&e.path(), acc, prog);
                }
            }
        } else {
            acc.0 += md.len();
            acc.1 += 1;
        }
    }
    walk(p, &mut acc, prog);
    acc
}

pub fn copy_tree(src: &Path, dst: &Path, p: &Progress) -> io::Result<()> {
    p.check()?;
    let md = fs::symlink_metadata(src)?;
    if md.is_dir() {
        fs::create_dir_all(dst)?;
        for e in fs::read_dir(src)? {
            let e = e?;
            copy_tree(&e.path(), &dst.join(e.file_name()), p)?;
        }
    } else if md.file_type().is_symlink() {
        let t = fs::read_link(src)?;
        #[cfg(unix)] std::os::unix::fs::symlink(t, dst)?;
        #[cfg(windows)] { if src.is_dir() { std::os::windows::fs::symlink_dir(t, dst)?; } else { std::os::windows::fs::symlink_file(t, dst)?; } }
    } else {
        p.set_name(&src.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default());
        let mut r = fs::File::open(src)?;
        let mut w = io::BufWriter::with_capacity(256 * 1024, fs::File::create(dst)?);
        let res = pcopy(&mut r, &mut w, p).and_then(|_| io::Write::flush(&mut w));
        if let Err(e) = res {
            drop(w);
            let _ = fs::remove_file(dst);
            return Err(e);
        }
        if let Ok(m) = md.modified() {
            let _ = filetime::set_file_mtime(dst, filetime::FileTime::from_system_time(m));
        }
    }
    Ok(())
}

pub fn remove_any(p: &Path) -> io::Result<()> {
    let md = fs::symlink_metadata(p)?;
    if md.is_dir() {
        fs::remove_dir_all(p)
    } else {
        fs::remove_file(p)
    }
}

fn staged_path(target: &Path) -> PathBuf {
    let name = target.file_name().unwrap_or_default().to_string_lossy();
    let seq = STAGE_SEQ.fetch_add(1, Ordering::Relaxed);
    let candidate = target.with_file_name(format!(".{name}.archbox-{}-{seq}.part", std::process::id()));
    unique_path(&candidate)
}

fn copy_staged(src: &Path, target: &Path, p: &Progress) -> io::Result<()> {
    let stage = staged_path(target);
    if let Err(error) = copy_tree(src, &stage, p) {
        let _ = remove_any(&stage);
        return Err(error);
    }
    if let Err(error) = fs::rename(&stage, target) {
        let _ = remove_any(&stage);
        return Err(error);
    }
    Ok(())
}

fn rollback_paste(done: &[(PathBuf, PathBuf)], cut: bool) -> Vec<String> {
    let mut failures = Vec::new();
    for (src, target) in done.iter().rev() {
        let result = if cut {
            if let Some(parent) = src.parent() { let _ = fs::create_dir_all(parent); }
            if fs::rename(target, src).is_ok() {
                Ok(())
            } else {
                let progress = Progress::default();
                match copy_staged(target, src, &progress) {
                    Ok(()) => match remove_any(target) {
                        Ok(()) => Ok(()),
                        Err(error) => { let _ = remove_any(src); Err(error) }
                    },
                    Err(error) => Err(error),
                }
            }
        } else {
            remove_any(target)
        };
        if let Err(error) = result {
            failures.push(format!("{}: {error}", target.display()));
        }
    }
    failures
}

/// Copy or move `srcs` into folder `dest`. Name clashes get " (1)" style names.
/// Returns (source, created path) for every item placed.
pub fn paste(srcs: &[PathBuf], dest: &Path, cut: bool, p: &Progress) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    for s in srcs {
        if dest.starts_with(s) {
            return Err(format!("Cannot place \"{}\" inside itself", s.file_name().unwrap_or_default().to_string_lossy()));
        }
    }
    let total: u64 = srcs.iter().map(|s| tree_size(s, Some(p)).0).sum();
    p.total.store(total.max(1), Ordering::Relaxed);
    let mut done = vec![];
    for s in srcs {
        p.check().map_err(|e| e.to_string())?;
        let name = s.file_name().ok_or("bad path")?;
        let mut target = dest.join(name);
        if target == *s {
            if cut {
                continue;
            }
            target = unique_path(&target);
        } else if target.exists() {
            target = unique_path(&target);
        }
        if cut && fs::rename(s, &target).is_ok() {
            p.add(tree_size(&target, None).0);
            done.push((s.clone(), target));
            continue;
        }
        if let Err(error) = copy_staged(s, &target, p) {
            let rollback = rollback_paste(&done, cut);
            let detail = if rollback.is_empty() { String::new() } else { format!("; rollback was incomplete: {}", rollback.join("; ")) };
            return Err(format!("{error}{detail}"));
        }
        if cut {
            if let Err(error) = remove_any(s) {
                let rollback = rollback_paste(&done, true);
                let detail = if rollback.is_empty() { String::new() } else { format!("; rollback was incomplete: {}", rollback.join("; ")) };
                return Err(format!("Could not remove source {}: {error}; the complete copy was retained at {}{detail}", s.display(), target.display()));
            }
        }
        done.push((s.clone(), target));
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("archbox-ops-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn cancelled_tree_copy_removes_partial_staging_and_keeps_source() {
        let root = temp_dir("cancel-copy");
        let src = root.join("from").join("source");
        let dest = root.join("to");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir(&dest).unwrap();
        fs::write(src.join("payload"), vec![7; 64 * 1024]).unwrap();
        let progress = Progress::default();
        progress.cancel.store(true, Ordering::Relaxed);
        assert!(paste(&[src.clone()], &dest, false, &progress).is_err());
        assert!(src.join("payload").exists());
        assert_eq!(fs::read_dir(&dest).unwrap().count(), 0);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn move_into_existing_name_uses_staged_copy_and_preserves_both_items() {
        let root = temp_dir("collision");
        let src_dir = root.join("from");
        let dst_dir = root.join("to");
        fs::create_dir_all(&src_dir).unwrap();
        fs::create_dir_all(&dst_dir).unwrap();
        fs::write(src_dir.join("item"), b"new").unwrap();
        fs::write(dst_dir.join("item"), b"old").unwrap();
        let progress = Progress::default();
        let moved = paste(&[src_dir.join("item")], &dst_dir, true, &progress).unwrap();
        assert!(!src_dir.join("item").exists());
        assert_eq!(fs::read(dst_dir.join("item")).unwrap(), b"old");
        assert_eq!(fs::read(&moved[0].1).unwrap(), b"new");
        assert_eq!(fs::read_dir(&dst_dir).unwrap().count(), 2);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn failed_multi_item_paste_rolls_back_earlier_items() {
        for cut in [false, true] {
            let root = temp_dir(if cut { "rollback-move" } else { "rollback-copy" });
            let src_dir = root.join("from");
            let dest = root.join("to");
            fs::create_dir_all(&src_dir).unwrap();
            fs::create_dir(&dest).unwrap();
            let first = src_dir.join("first");
            let missing = src_dir.join("missing");
            fs::write(&first, b"preserve me").unwrap();
            let result = paste(&[first.clone(), missing], &dest, cut, &Progress::default());
            assert!(result.is_err());
            assert_eq!(fs::read(&first).unwrap(), b"preserve me");
            assert_eq!(fs::read_dir(&dest).unwrap().count(), 0);
            let _ = fs::remove_dir_all(root);
        }
    }
}

pub fn delete(paths: &[PathBuf], p: &Progress) -> Result<usize, String> {
    p.total.store(paths.len() as u64, Ordering::Relaxed);
    let mut n = 0;
    for s in paths {
        p.check().map_err(|e| e.to_string())?;
        p.set_name(&s.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default());
        remove_any(s).map_err(|e| format!("{}: {e}", s.display()))?;
        p.add(1);
        n += 1;
    }
    Ok(n)
}

pub fn perm_string(mode: u32, is_dir: bool) -> String {
    let mut s = String::with_capacity(10);
    s.push(if is_dir { 'd' } else { '-' });
    for shift in [6, 3, 0] {
        let b = (mode >> shift) & 7;
        s.push(if b & 4 != 0 { 'r' } else { '-' });
        s.push(if b & 2 != 0 { 'w' } else { '-' });
        s.push(if b & 1 != 0 { 'x' } else { '-' });
    }
    s
}

/// Filesystem type of the mount containing `p` (from /proc/mounts).
pub fn fs_type(p: &Path) -> String {
    let Ok(m) = fs::read_to_string("/proc/mounts") else { return String::new() };
    let ps = p.to_string_lossy();
    let mut best = ("".to_string(), String::new());
    for l in m.lines() {
        let f: Vec<&str> = l.split_whitespace().collect();
        if f.len() < 3 {
            continue;
        }
        let mp = f[1];
        if (ps == mp || ps.starts_with(&format!("{}/", mp.trim_end_matches('/'))) || mp == "/") && mp.len() >= best.0.len() {
            best = (mp.to_string(), f[2].to_string());
        }
    }
    best.1
}
