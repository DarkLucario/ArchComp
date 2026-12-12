use arcbox::archive::*;
use std::path::{Path, PathBuf};

fn data(i: usize) -> Vec<u8> { (0..(300_000 + i * 7919)).map(|k| ((k * 131 + i * 7 + k / 777) % 251) as u8).collect() }
fn opts<'a>(dest: &'a Path, pwd: &'a str, only: Option<&'a [String]>, strip: &'a str, test: bool) -> ExtractOpts<'a> {
    ExtractOpts { dest, pwd, only, strip, overwrite: Overwrite::Replace, test_only: test }
}
fn check_full(dir: &Path, n: usize) { for i in 0..n { assert_eq!(std::fs::read(dir.join(format!("set/f{i}.bin"))).unwrap(), data(i), "f{i} in {}", dir.display()); } }

fn rar_volumes(ver: rars::ArchiveVersion, pwd: Option<&str>, solid: bool) -> Vec<Vec<u8>> {
    let mut b = rars::Builder::new(ver).store(true).solid(solid).password(pwd.map(|p| p.as_bytes().to_vec())).volume_size(Some(250_000));
    for i in 0..4 { b.add_bytes(format!("set/f{i}.bin").into_bytes(), data(i), None, None).unwrap(); }
    b.build_volumes(None).unwrap()
}

#[test]
fn multipart() {
    let base = std::env::temp_dir().join("arcbox_mp"); let _ = std::fs::remove_dir_all(&base); std::fs::create_dir_all(&base).unwrap();
    // ---- RAR5, new naming: name.partN.rar
    for (tag, pwd, solid) in [("plain", None, false), ("pw", Some("secret"), false), ("solid", None, true)] {
        let vols = rar_volumes(rars::ArchiveVersion::Rar50, pwd, solid);
        assert!(vols.len() >= 4, "expected several volumes, got {}", vols.len());
        let dir = base.join(format!("rar5_{tag}")); std::fs::create_dir_all(&dir).unwrap();
        let w = if vols.len() >= 10 { 2 } else { 1 };
        for (k, v) in vols.iter().enumerate() { std::fs::write(dir.join(format!("Backup.part{:0w$}.rar", k + 1)), v).unwrap(); }
        let p1 = dir.join(format!("Backup.part{:0w$}.rar", 1));
        let p3 = dir.join(format!("Backup.part{:0w$}.rar", 3));
        assert_eq!(volume_set(&p3).len(), vols.len());
        assert_eq!(first_volume(&p3), p1);
        let pw = pwd.unwrap_or("");
        // open from a middle part
        let l = list(&p3, Kind::Rar, pw).unwrap_or_else(|e| panic!("rar5 {tag} list {e}"));
        assert_eq!(l.iter().filter(|e| !e.is_dir).count(), 4, "{tag} {:?}", l.iter().map(|e| &e.path).collect::<Vec<_>>());
        let out = dir.join("out");
        let pr = Progress::default();
        extract(&p3, Kind::Rar, &opts(&out, pw, None, "", false), &pr).unwrap_or_else(|e| panic!("rar5 {tag} extract {e}"));
        check_full(&out, 4);
        assert!((pr.fraction() - 1.0).abs() < 1e-6, "{tag} progress {}", pr.fraction());
        // partial: one file that spans volumes
        let only = vec!["set/f2.bin".to_string()];
        let out2 = dir.join("one");
        extract(&p1, Kind::Rar, &opts(&out2, pw, Some(&only), "set", false), &Progress::default()).unwrap();
        assert_eq!(std::fs::read(out2.join("f2.bin")).unwrap(), data(2));
        assert!(!out2.join("f0.bin").exists());
        extract(&p1, Kind::Rar, &opts(&out, pw, None, "", true), &Progress::default()).unwrap_or_else(|e| panic!("rar5 {tag} test {e}"));
        if pwd.is_some() {
            let r = extract(&p1, Kind::Rar, &opts(&dir.join("bad"), "wrong", None, "", true), &Progress::default());
            assert!(matches!(r, Err(ArcError::WrongPassword)), "{tag} bad pw {r:?}");
        }
        // missing middle part
        std::fs::rename(&p3, dir.join("moved.bin")).unwrap();
        let r = list(&p1, Kind::Rar, pw);
        let msg = r.map(|_| String::new()).unwrap_or_else(|e| e.to_string());
        assert!(msg.contains("part 3 is missing"), "{tag} missing: {msg}");
        println!("rar5 {tag}: {} volumes ok; missing-part message: {msg}", vols.len());
    }
    // ---- old naming: name.rar, name.r00, name.r01 …
    let vols = rar_volumes(rars::ArchiveVersion::Rar50, None, false);
    let dir = base.join("old"); std::fs::create_dir_all(&dir).unwrap();
    for (k, v) in vols.iter().enumerate() {
        let n = if k == 0 { "Movie.rar".to_string() } else { format!("Movie.r{:02}", k - 1) };
        std::fs::write(dir.join(n), v).unwrap();
    }
    assert_eq!(detect(&dir.join("Movie.r01")), Some(Kind::Rar));
    assert_eq!(volume_set(&dir.join("Movie.r01")).len(), vols.len());
    extract(&dir.join("Movie.r01"), Kind::Rar, &opts(&dir.join("out"), "", None, "", false), &Progress::default()).unwrap();
    check_full(&dir.join("out"), 4);
    println!("old-style .rar/.rNN: {} volumes ok", vols.len());
    // ---- RAR4 volumes (if the writer supports them)
    let r4 = std::panic::catch_unwind(|| rar_volumes(rars::ArchiveVersion::Rar29, None, false));
    if let Ok(vols) = r4 {
        let dir = base.join("rar4"); std::fs::create_dir_all(&dir).unwrap();
        for (k, v) in vols.iter().enumerate() { std::fs::write(dir.join(format!("Old4.part{}.rar", k + 1)), v).unwrap(); }
        extract(&dir.join("Old4.part2.rar"), Kind::Rar, &opts(&dir.join("out"), "", None, "", false), &Progress::default()).unwrap();
        check_full(&dir.join("out"), 4);
        println!("rar4 volumes: {} ok", vols.len());
    } else {
        println!("rar4 volumes: writer can't create them (reader still supports RAR4 sets)");
    }
    // ---- numbered split files: .7z.001, .zip.001, .tar.gz.001
    let src = base.join("srcset/set"); std::fs::create_dir_all(&src).unwrap();
    for i in 0..4 { std::fs::write(src.join(format!("f{i}.bin")), data(i)).unwrap(); }
    for (fmt, pwd) in [(Format::SevenZ, ""), (Format::SevenZ, "secret"), (Format::Zip, ""), (Format::Zip, "secret"), (Format::TarGz, ""), (Format::TarXz, "")] {
        let whole = base.join(format!("whole.{}", fmt.ext()));
        let _ = std::fs::remove_file(&whole);
        compress(&[src.clone()], &whole, fmt, 0, pwd, false, &Progress::default()).unwrap();
        let bytes = std::fs::read(&whole).unwrap();
        let dir = base.join(format!("split_{}_{}", fmt.ext(), pwd)); std::fs::create_dir_all(&dir).unwrap();
        let chunk = bytes.len() / 3 + 1;
        let mut parts: Vec<PathBuf> = vec![];
        for (k, c) in bytes.chunks(chunk).enumerate() { let p = dir.join(format!("Files.{}.{:03}", fmt.ext(), k + 1)); std::fs::write(&p, c).unwrap(); parts.push(p); }
        let mid = &parts[1];
        let k = detect(mid).unwrap_or_else(|| panic!("detect {}", mid.display()));
        let l = list(mid, k, pwd).unwrap_or_else(|e| panic!("{fmt:?} list {e}"));
        assert_eq!(l.iter().filter(|e| !e.is_dir).count(), 4, "{fmt:?}");
        extract(mid, k, &opts(&dir.join("out"), pwd, None, "", false), &Progress::default()).unwrap_or_else(|e| panic!("{fmt:?} extract {e}"));
        check_full(&dir.join("out"), 4);
        assert_eq!(src_len(mid), bytes.len() as u64);
        // missing last part -> error, not garbage
        std::fs::remove_file(parts.last().unwrap()).unwrap();
        let r = extract(&parts[0], k, &opts(&dir.join("out2"), pwd, None, "", true), &Progress::default());
        assert!(r.is_err(), "{fmt:?} truncated set should fail");
        println!("split {:?} pw={pwd:?}: {} parts ok; truncated -> {}", fmt, parts.len(), r.unwrap_err());
    }
}
