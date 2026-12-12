//! Undo / redo for file operations.
//!
//! Every undoable operation is stored as a list of moves `(a, b)`: doing the
//! operation moves `a` to `b`, undoing it moves `b` back to `a`. Operations that
//! create or remove files use a hidden per-volume trash folder for the side
//! that "doesn't exist", so undo and redo are plain renames:
//!   delete   = (file, trash slot)
//!   copy/new = (trash slot, created file)
//!   rename / move = (old path, new path)
//! Trash folders are emptied when records fall off the history and on start-up.
use crate::archive::Progress;
use crate::ops;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

pub const TRASH: &str = ".Recycle Bin";
pub const MAX: usize = 40;

#[derive(Clone, Debug)]
pub struct Rec {
    pub label: String,
    pub moves: Vec<(PathBuf, PathBuf)>,
}

/// What background operations report back to the UI thread.
pub enum Event {
    /// A new operation finished (clears the redo list).
    New(Rec),
    /// An undo (`true`) or redo (`false`) finished.
    Applied(Rec, bool, Result<(), String>),
}

static EVENTS: Mutex<Vec<Event>> = Mutex::new(Vec::new());
static SEQ: AtomicU64 = AtomicU64::new(0);

pub fn record(label: &str, moves: Vec<(PathBuf, PathBuf)>) {
    if moves.is_empty() {
        return;
    }
    if let Ok(mut q) = EVENTS.lock() {
        q.push(Event::New(Rec { label: label.into(), moves }));
    }
}

pub fn report(rec: Rec, undo: bool, r: Result<(), String>) {
    if let Ok(mut q) = EVENTS.lock() {
        q.push(Event::Applied(rec, undo, r));
    }
}

pub fn drain() -> Vec<Event> {
    EVENTS.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default()
}

/// The storage volume root a path lives on (where its trash folder goes).
pub fn volume_root(p: &Path) -> Option<PathBuf> {
    let c: Vec<_> = p.components().map(|c| c.as_os_str().to_string_lossy().to_string()).collect();
    // ["/", "storage", "emulated", "0", ...] or ["/", "storage", "XXXX-XXXX", ...]
    if c.len() >= 4 && c[1] == "storage" && c[2] == "emulated" {
        return Some(PathBuf::from(format!("/storage/emulated/{}", c[3])));
    }
    if c.len() >= 3 && c[1] == "storage" && c[2] != "emulated" && c[2] != "self" {
        return Some(PathBuf::from(format!("/storage/{}", c[2])));
    }
    if let Ok(r) = std::env::var("ARCHBOX_TEST_VOLUME") {
        let r = PathBuf::from(r);
        if p.starts_with(&r) {
            return Some(r);
        }
    }
    None
}

/// A fresh, unused location in the trash for `p` (same volume, same file name).
pub fn slot(p: &Path) -> Option<PathBuf> {
    let root = volume_root(p)?.join(TRASH);
    if !root.exists() {
        std::fs::create_dir_all(&root).ok()?;
        let _ = std::fs::write(root.join(".nomedia"), b"");
    }
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let d = root.join(format!("{t}-{n}"));
    Some(d.join(p.file_name()?))
}

pub fn in_trash(p: &Path) -> bool {
    p.components().any(|c| c.as_os_str() == TRASH)
}

/// Move a file or folder; rename when possible, copy + delete across volumes.
pub fn move_any(a: &Path, b: &Path) -> Result<(), String> {
    if b.exists() {
        return Err(format!("\"{}\" already exists", b.display()));
    }
    if !a.exists() && std::fs::symlink_metadata(a).is_err() {
        return Err(format!("\"{}\" no longer exists", a.display()));
    }
    if let Some(d) = b.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    if std::fs::rename(a, b).is_ok() {
        return Ok(());
    }
    let p = Progress::default();
    ops::copy_tree(a, b, &p).map_err(|e| e.to_string())?;
    ops::remove_any(a).map_err(|e| e.to_string())
}

/// Undo (`undo = true`) or redo a record.
pub fn apply(rec: &Rec, undo: bool) -> Result<(), String> {
    if undo {
        for (a, b) in rec.moves.iter().rev() {
            move_any(b, a)?;
            cleanup(b);
        }
    } else {
        for (a, b) in &rec.moves {
            move_any(a, b)?;
            cleanup(a);
        }
    }
    Ok(())
}

/// Remove an emptied trash slot folder.
fn cleanup(p: &Path) {
    if in_trash(p) {
        if let Some(d) = p.parent() {
            let _ = std::fs::remove_dir(d);
        }
    }
}

/// Permanently delete whatever of this record currently sits in the trash.
pub fn purge(rec: &Rec) {
    for (a, b) in &rec.moves {
        for p in [a, b] {
            if in_trash(p) && std::fs::symlink_metadata(p).is_ok() {
                let _ = ops::remove_any(p);
                cleanup(p);
            }
        }
    }
}

/// Empty every trash folder (start-up).
pub fn purge_all() {
    let mut roots = vec![PathBuf::from("/storage/emulated/0")];
    if let Ok(rd) = std::fs::read_dir("/storage") {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if n != "emulated" && n != "self" {
                roots.push(e.path());
            }
        }
    }
    for r in roots {
        let t = r.join(TRASH);
        if t.exists() {
            let _ = std::fs::remove_dir_all(&t);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delete_copy_rename_roundtrip() {
        let root = std::env::temp_dir().join("archbox-undo-test");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("dir/sub")).unwrap();
        std::fs::write(root.join("dir/sub/a.txt"), "hello").unwrap();
        std::fs::write(root.join("f.txt"), "x").unwrap();
        std::env::set_var("ARCHBOX_TEST_VOLUME", &root);

        // delete a folder
        let s = slot(&root.join("dir")).unwrap();
        let del = Rec { label: "Delete".into(), moves: vec![(root.join("dir"), s.clone())] };
        apply(&del, false).unwrap();
        assert!(!root.join("dir").exists() && s.join("sub/a.txt").exists());
        apply(&del, true).unwrap();
        assert_eq!(std::fs::read_to_string(root.join("dir/sub/a.txt")).unwrap(), "hello");
        assert!(!s.exists());

        // rename
        let rn = Rec { label: "Rename".into(), moves: vec![(root.join("f.txt"), root.join("g.txt"))] };
        apply(&rn, false).unwrap();
        assert!(root.join("g.txt").exists());
        apply(&rn, true).unwrap();
        assert!(root.join("f.txt").exists() && !root.join("g.txt").exists());

        // copy: undo sends the copy to the trash, redo brings it back, purge removes it
        std::fs::copy(root.join("f.txt"), root.join("copy.txt")).unwrap();
        let cp = Rec { label: "Copy".into(), moves: vec![(slot(&root.join("copy.txt")).unwrap(), root.join("copy.txt"))] };
        apply(&cp, true).unwrap();
        assert!(!root.join("copy.txt").exists());
        apply(&cp, false).unwrap();
        assert!(root.join("copy.txt").exists());
        apply(&cp, true).unwrap();
        purge(&cp);
        assert!(!cp.moves[0].0.exists());

        // refuses to overwrite
        std::fs::write(root.join("h.txt"), "1").unwrap();
        std::fs::write(root.join("i.txt"), "2").unwrap();
        let clash = Rec { label: "Rename".into(), moves: vec![(root.join("h.txt"), root.join("i.txt"))] };
        assert!(apply(&clash, false).is_err());
        assert_eq!(std::fs::read_to_string(root.join("i.txt")).unwrap(), "2");
        assert_eq!(volume_root(Path::new("/storage/emulated/0/Download/x")).unwrap(), PathBuf::from("/storage/emulated/0"));
        assert_eq!(volume_root(Path::new("/storage/1234-ABCD/ROMs")).unwrap(), PathBuf::from("/storage/1234-ABCD"));
    }
}
