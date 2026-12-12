//! Split APK bundles (.apks / .xapk / .apkm): pick the parts this device needs
//! and stream them into an install session.
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

pub const EXTS: [&str; 3] = ["apks", "xapk", "apkm"];

pub fn is_bundle(name: &str) -> bool {
    let n = name.to_lowercase();
    EXTS.iter().any(|e| n.ends_with(&format!(".{e}")))
}

const ABIS: [&str; 7] = ["arm64_v8a", "armeabi_v7a", "armeabi", "x86_64", "x86", "mips64", "mips"];

#[derive(Debug, Clone)]
pub struct Part {
    pub entry: String,
    pub size: u64,
}

#[derive(Debug, Default)]
pub struct Plan {
    /// APK parts to install, base first.
    pub parts: Vec<Part>,
    /// Zip entry of the base APK.
    pub base: String,
    /// Split names that were skipped (other ABIs).
    pub skipped: Vec<String>,
    /// OBB entries (xapk): (zip entry, path relative to Android/obb).
    pub obb: Vec<(String, String)>,
}

fn file_name(entry: &str) -> &str {
    entry.rsplit('/').next().unwrap_or(entry)
}

/// ABI named by a split, e.g. "split_config.arm64_v8a.apk" -> Some("arm64_v8a").
fn split_abi(name: &str) -> Option<&'static str> {
    let stem = name.strip_suffix(".apk").unwrap_or(name).to_lowercase();
    let last = stem.rsplit('.').next().unwrap_or("");
    ABIS.iter().copied().find(|a| *a == last)
}

fn is_config(name: &str) -> bool {
    let n = name.to_lowercase();
    n.starts_with("config.") || n.starts_with("split_")
}

/// Decide which APKs of a bundle to install on a device with `abis`
/// (e.g. ["arm64-v8a", "armeabi-v7a"], most preferred first).
pub fn plan(path: &Path, abis: &[String]) -> Result<Plan, String> {
    let f = File::open(path).map_err(|e| e.to_string())?;
    let mut z = zip::ZipArchive::new(BufReader::new(f)).map_err(|e| format!("Not a valid bundle: {e}"))?;
    let mut apks: Vec<Part> = vec![];
    let mut obb = vec![];
    for i in 0..z.len() {
        let e = z.by_index_raw(i).map_err(|e| e.to_string())?;
        if e.is_dir() {
            continue;
        }
        let name = e.name().map_err(|e| e.to_string())?.to_string();
        let lower = name.to_lowercase();
        if lower.starts_with("android/obb/") {
            obb.push((name.clone(), name["android/obb/".len()..].to_string()));
        } else if lower.ends_with(".apk") && !name.contains('/') {
            apks.push(Part { entry: name, size: e.size() });
        }
    }
    if apks.is_empty() {
        return Err("No APK files found in this bundle".into());
    }
    let base = apks
        .iter()
        .find(|p| p.entry.eq_ignore_ascii_case("base.apk"))
        .or_else(|| apks.iter().filter(|p| !is_config(&p.entry)).max_by_key(|p| p.size))
        .map(|p| p.entry.clone())
        .ok_or("Could not find the base APK in this bundle")?;

    // the device's best ABI that this bundle actually ships
    let dev: Vec<String> = abis.iter().map(|a| a.replace('-', "_").to_lowercase()).collect();
    let shipped: Vec<&str> = apks.iter().filter_map(|p| split_abi(file_name(&p.entry))).collect();
    let pick = dev.iter().find(|d| shipped.contains(&d.as_str())).cloned();
    if !shipped.is_empty() && pick.is_none() {
        return Err(format!("This bundle has no native code for this device ({})", abis.join(", ")));
    }

    let mut plan = Plan { base: base.clone(), obb, ..Default::default() };
    for p in apks {
        match split_abi(file_name(&p.entry)) {
            Some(a) if Some(a) != pick.as_deref() => plan.skipped.push(p.entry),
            _ => plan.parts.push(p),
        }
    }
    plan.parts.sort_by_key(|p| (p.entry != base, p.entry.clone()));
    Ok(plan)
}

/// Stream zip entry `entry` of `path` through `write` in chunks.
pub fn stream(path: &Path, entry: &str, write: &mut dyn FnMut(&[u8]) -> Result<(), String>, mut tick: impl FnMut(u64) -> bool) -> Result<(), String> {
    let f = File::open(path).map_err(|e| e.to_string())?;
    let mut z = zip::ZipArchive::new(BufReader::new(f)).map_err(|e| e.to_string())?;
    let mut r = z.by_name(entry).map_err(|e| format!("{entry}: {e}"))?;
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = r.read(&mut buf).map_err(|e| format!("{entry}: {e}"))?;
        if n == 0 {
            return Ok(());
        }
        write(&buf[..n])?;
        if !tick(n as u64) {
            return Err("cancelled".into());
        }
    }
}

/// Extract one entry to a file.
pub fn extract_entry(path: &Path, entry: &str, out: &PathBuf) -> Result<(), String> {
    if let Some(d) = out.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let mut o = File::create(out).map_err(|e| format!("{}: {e}", out.display()))?;
    stream(path, entry, &mut |c| std::io::Write::write_all(&mut o, c).map_err(|e| e.to_string()), |_| true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn make(names: &[(&str, usize)]) -> PathBuf {
        let p = std::env::temp_dir().join(format!("bundle-test-{}.apks", names.len() * 7919 + names[0].1));
        let mut w = zip::ZipWriter::new(File::create(&p).unwrap());
        for (n, sz) in names {
            w.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(&vec![7u8; *sz]).unwrap();
        }
        w.finish().unwrap();
        p
    }

    #[test]
    fn picks_matching_abi() {
        let p = make(&[("base.apk", 100), ("split_config.arm64_v8a.apk", 10), ("split_config.armeabi_v7a.apk", 10), ("split_config.x86_64.apk", 10), ("split_config.en.apk", 5), ("split_config.xxhdpi.apk", 5), ("toc.pb", 3)]);
        let pl = plan(&p, &["arm64-v8a".into(), "armeabi-v7a".into()]).unwrap();
        let names: Vec<_> = pl.parts.iter().map(|x| x.entry.as_str()).collect();
        assert_eq!(names, ["base.apk", "split_config.arm64_v8a.apk", "split_config.en.apk", "split_config.xxhdpi.apk"]);
        assert_eq!(pl.skipped.len(), 2);
        let mut n = 0u64;
        for part in &pl.parts {
            stream(&p, &part.entry, &mut |c| {
                n += c.len() as u64;
                Ok(())
            }, |_| true)
            .unwrap();
        }
        assert_eq!(n, 120);
    }

    #[test]
    fn xapk_layout_falls_back_to_32bit() {
        let p = make(&[("com.example.game.apk", 300), ("config.armeabi_v7a.apk", 20), ("config.en.apk", 1), ("Android/obb/com.example.game/main.1.com.example.game.obb", 50), ("icon.png", 4), ("manifest.json", 2)]);
        let pl = plan(&p, &["arm64-v8a".into(), "armeabi-v7a".into()]).unwrap();
        assert_eq!(pl.base, "com.example.game.apk");
        assert_eq!(pl.parts.len(), 3);
        assert_eq!(pl.obb[0].1, "com.example.game/main.1.com.example.game.obb");
    }

    #[test]
    fn rejects_wrong_abi() {
        let p = make(&[("base.apk", 99), ("split_config.x86.apk", 10)]);
        assert!(plan(&p, &["arm64-v8a".into()]).is_err());
    }
}
/// Extract only the base APK and resource/configuration splits for icon loading.
/// Names are flattened and bounded; cache identity includes file metadata.
pub fn icon_apks(path:&Path,cache:&Path)->Result<(PathBuf,Vec<String>),String>{
    use std::hash::{Hash,Hasher};
    let meta=std::fs::metadata(path).map_err(|e|e.to_string())?;let mut h=std::collections::hash_map::DefaultHasher::new();path.hash(&mut h);meta.len().hash(&mut h);meta.modified().ok().hash(&mut h);
    let dest=cache.join(format!("{:x}",h.finish()));std::fs::create_dir_all(&dest).map_err(|e|e.to_string())?;
    let plan=plan(path,&["arm64-v8a".into(),"armeabi-v7a".into(),"x86_64".into(),"x86".into()])?;
    let mut base=None;let mut splits=vec![];
    for part in &plan.parts {
        if split_abi(&part.entry).is_some(){continue;}
        if part.size>256<<20{return Err("APK resource split exceeds icon-preview limit".into());}
        let p=dest.join(file_name(&part.entry));
        if !p.is_file() || std::fs::metadata(&p).map(|m|m.len()!=part.size).unwrap_or(true){let tmp=p.with_extension("tmp");extract_entry(path,&part.entry,&tmp)?;std::fs::rename(tmp,&p).map_err(|e|e.to_string())?;}
        if part.entry==plan.base {base=Some(p);}else{splits.push(p.to_string_lossy().into_owned());}
    }
    Ok((base.ok_or("Missing base APK")?,splits))
}
