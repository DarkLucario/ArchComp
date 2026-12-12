//! Root mode: list and change folders the app can't reach, through `su`.
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub static ENABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

const SU_PATHS: [&str; 7] = ["/system/bin/su", "/system/xbin/su", "/sbin/su", "/su/bin/su", "/debug_ramdisk/su", "/system_ext/bin/su", "/product/bin/su"];

fn su() -> Option<String> {
    if let Ok(s) = std::env::var("ARCHBOX_SU") {
        return Some(s);
    }
    SU_PATHS.iter().find(|p| Path::new(p).exists()).map(|p| p.to_string())
}

pub fn available() -> Option<String> {
    su()
}

pub fn on() -> bool {
    (ENABLED.load(std::sync::atomic::Ordering::Relaxed) || DATA_ENABLED.load(std::sync::atomic::Ordering::Relaxed)) && available_backend()
}
pub fn allowed(path: &Path) -> bool {
    let components: Vec<_> = path.components().collect();
    let protected = components.windows(2).any(|pair| pair[0].as_os_str() == "Android" && (pair[1].as_os_str() == "data" || pair[1].as_os_str() == "obb"));
    available_backend() && (ENABLED.load(std::sync::atomic::Ordering::Relaxed) || (protected && DATA_ENABLED.load(std::sync::atomic::Ordering::Relaxed)))
}
fn available_backend() -> bool {
    if BACKEND.load(std::sync::atomic::Ordering::Relaxed) == 1 { Path::new(&*SHIZUKU_DEX.lock().unwrap()).is_file() } else { su().is_some() }
}
fn command() -> Result<Command, String> {
    if BACKEND.load(std::sync::atomic::Ordering::Relaxed) == 1 {
        let dex = SHIZUKU_DEX.lock().unwrap().clone();
        if !Path::new(&dex).is_file() { return Err("Import rish_shizuku.dex from Shizuku first".into()); }
        let mut c = Command::new("/system/bin/app_process");
        c.arg(format!("-Djava.class.path={dex}")).args(["/system/bin", "--nice-name=archbox-rish", "rikka.shizuku.shell.ShizukuShellLoader"]);
        c.env("RISH_APPLICATION_ID", "org.archcomp.archbox");
        Ok(c)
    } else { Ok(Command::new(su().ok_or("SU is not available")?)) }
}
pub fn protect_dex(path: &Path) {
    #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o400)); }
    #[cfg(not(unix))] let _ = path;
}

/// Single-quote a path for sh.
pub fn q(p: &Path) -> String {
    format!("'{}'", p.to_string_lossy().replace('\'', "'\\''"))
}

pub fn run(cmd: &str) -> Result<String, String> {
    let o = command()?.arg("-c").arg(cmd).stdin(Stdio::null()).output().map_err(|e| format!("su: {e}"))?;
    if !o.status.success() {
        let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
        return Err(if err.is_empty() { "Root command failed (access denied?)".into() } else { err });
    }
    Ok(String::from_utf8_lossy(&o.stdout).to_string())
}

pub struct RootEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub mtime: Option<i64>,
}

pub fn list(dir: &Path) -> Result<Vec<RootEntry>, String> {
    let cmd = format!(
        "cd {} || exit 1; for f in * .*; do case \"$f\" in .|..) continue;; esac; [ -e \"$f\" ] || [ -L \"$f\" ] || continue; stat -c '%F|%s|%Y|%n' -- \"$f\"; done",
        q(dir)
    );
    if !allowed(dir) { return Err("Privileged access is disabled for this path".into()); }
    let out = run(&cmd)?;
    let mut v = vec![];
    for l in out.lines() {
        let mut it = l.splitn(4, '|');
        let (Some(ty), Some(sz), Some(mt), Some(name)) = (it.next(), it.next(), it.next(), it.next()) else { continue };
        v.push(RootEntry { name: name.to_string(), is_dir: ty == "directory", size: sz.parse().unwrap_or(0), mtime: mt.parse().ok() });
    }
    Ok(v)
}

fn many(cmd: &str, paths: &[PathBuf]) -> String {
    let mut s = cmd.to_string();
    for p in paths {
        s.push(' ');
        s.push_str(&q(p));
    }
    s
}

pub fn delete(paths: &[PathBuf]) -> Result<(), String> {
    if paths.iter().any(|p| !allowed(p)) { return Err("Privileged operations are disabled for this path".into()); }
    run(&many("rm -rf --", paths)).map(|_| ())
}
pub fn mkdir(p: &Path) -> Result<(), String> {
    if !allowed(p) { return Err("Privileged operations are disabled for this path".into()); }
    run(&format!("mkdir -p -- {}", q(p))).map(|_| ())
}
pub fn touch(p: &Path) -> Result<(), String> {
    if !allowed(p) { return Err("Privileged operations are disabled for this path".into()); }
    run(&format!("touch -- {}", q(p))).map(|_| ())
}
pub fn rename(a: &Path, b: &Path) -> Result<(), String> {
    if !allowed(b) { return Err("Privileged operations are disabled for this path".into()); }
    run(&format!("mv -- {} {}", q(a), q(b))).map(|_| ())
}
pub fn copy_into(srcs: &[PathBuf], dest: &Path, cut: bool) -> Result<(), String> {
    let mut v = srcs.to_vec();
    v.push(dest.to_path_buf());
    if !allowed(dest) {
        // Never use privileged writes outside the authorized directory scope.
        // Read the authorized source with privilege, but create output as the app.
        for src in srcs {
            if !allowed(src) { return Err("Privileged source access is disabled".into()); }
            let name = src.file_name().ok_or("Invalid source name")?;
            copy_out(src, &dest.join(name))?;
        }
        if cut { delete(srcs)?; }
        return Ok(());
    }
    run(&many(if cut { "mv -f --" } else { "cp -a --" }, &v))?;
    if FIX_CONTEXT.load(std::sync::atomic::Ordering::Relaxed) && ["/data", "/system", "/sys"].iter().any(|p| dest.starts_with(p)) {
        for src in srcs { if let Some(name) = src.file_name() { run(&format!("restorecon -R -- {}", q(&dest.join(name))))?; } }
    }
    Ok(())
}

/// Copy a file the app can't read to `out` (for opening archives in protected folders).
pub fn read_to(src: &Path, out: &Path) -> io::Result<()> {
    if !allowed(src) { return Err(io::Error::other("Privileged access is disabled for this path")); }
    let f = std::fs::File::create(out)?;
    let st = command().map_err(io::Error::other)?.arg("-c").arg(format!("cat {}", q(src))).stdin(Stdio::null()).stdout(f).status()?;
    if !st.success() {
        return Err(io::Error::other("root read failed"));
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn fake_su() {
        // a stand-in "su" that just runs the command with sh
        let base = std::env::temp_dir().join("archbox-root");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("d/sub")).unwrap();
        std::fs::write(base.join("d/it's a file.txt"), "x").unwrap();
        std::fs::write(base.join("d/.hidden"), "h").unwrap();
        let su = base.join("su");
        std::fs::write(&su, "#!/bin/sh\n[ \"$1\" = \"-c\" ] && shift\nexec sh -c \"$1\"\n").unwrap();
        std::process::Command::new("chmod").arg("+x").arg(&su).status().unwrap();
        std::env::set_var("ARCHBOX_SU", &su);
        ENABLED.store(true, std::sync::atomic::Ordering::Relaxed);
        let mut l = list(&base.join("d")).unwrap();
        l.sort_by(|a, b| a.name.cmp(&b.name));
        let names: Vec<_> = l.iter().map(|e| (e.name.as_str(), e.is_dir)).collect();
        assert_eq!(names, vec![(".hidden", false), ("it's a file.txt", false), ("sub", true)]);
        rename(&base.join("d/it's a file.txt"), &base.join("d/b.txt")).unwrap();
        copy_into(&[base.join("d/b.txt")], &base.join("d/sub"), false).unwrap();
        assert!(base.join("d/sub/b.txt").exists());
        let out = base.join("copy.txt");
        read_to(&base.join("d/b.txt"), &out).unwrap();
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "x");
        delete(&[base.join("d/sub")]).unwrap();
        assert!(!base.join("d/sub").exists());
    }
}

pub static DATA_ENABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub static FIX_CONTEXT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub static BACKEND: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
pub static SHIZUKU_DEX: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

fn copy_out(src: &Path, dest: &Path) -> Result<(), String> {
    // test -d only reads metadata; output creation uses normal app permissions.
    let is_dir = run(&format!("if [ -d {} ]; then printf directory; fi", q(src)))? == "directory";
    if is_dir {
        std::fs::create_dir_all(dest).map_err(|e| e.to_string())?;
        for entry in list(src)? {
            if Path::new(&entry.name).components().count() != 1 || entry.name == "." || entry.name == ".." { return Err("Invalid directory entry".into()); }
            copy_out(&src.join(&entry.name), &dest.join(&entry.name))?;
        }
        Ok(())
    } else { read_to(src, dest).map_err(|e| e.to_string()) }
}
