use arcbox::archive::*;
use std::path::Path;

fn data(i: usize) -> Vec<u8> { (0..(40_000 + i * 7919)).map(|k| ((k * 31 + i * 7) % 251) as u8).collect() }

fn make(path: &Path, ver: rars::ArchiveVersion, solid: bool, pwd: Option<&str>, hdr: bool) {
    let mut b = rars::Builder::new(ver).solid(solid).password(pwd.map(|p| p.as_bytes().to_vec())).header_encryption(hdr);
    b.add_bytes(b"docs/readme.txt".to_vec(), b"hello from rar".repeat(50), Some(0x5a5a5a5a), None).unwrap();
    for i in 0..4 { b.add_bytes(format!("docs/sub/file{i}.bin").into_bytes(), data(i), None, None).unwrap(); }
    b.add_bytes(b"top.txt".to_vec(), b"top level".to_vec(), None, None).unwrap();
    std::fs::write(path, b.to_bytes().unwrap()).unwrap();
}

#[test]
fn rar_roundtrip() {
    let base = std::env::temp_dir().join("arcbox_rar"); let _ = std::fs::remove_dir_all(&base); std::fs::create_dir_all(&base).unwrap();
    let cases = [
        ("rar5.rar", rars::ArchiveVersion::Rar50, false, None, false),
        ("rar5_solid.rar", rars::ArchiveVersion::Rar50, true, None, false),
        ("rar5_pw.rar", rars::ArchiveVersion::Rar50, false, Some("secret"), false),
        ("rar5_hdr.rar", rars::ArchiveVersion::Rar50, true, Some("secret"), true),
        ("rar4.rar", rars::ArchiveVersion::Rar29, false, None, false),
        ("rar4_solid.rar", rars::ArchiveVersion::Rar29, true, None, false),
        ("rar4_pw.rar", rars::ArchiveVersion::Rar29, false, Some("secret"), false),
    ];
    for (name, ver, solid, pwd, hdr) in cases {
        let f = base.join(name);
        make(&f, ver, solid, pwd, hdr);
        let k = detect(&f).unwrap();
        assert_eq!(k, Kind::Rar);
        let pw = pwd.unwrap_or("");
        if hdr {
            assert!(matches!(list(&f, k, ""), Err(ArcError::NeedPassword)), "{name} hdr list w/o pw");
        }
        let l = list(&f, k, pw).unwrap_or_else(|e| panic!("{name} list {e}"));
        assert!(l.iter().any(|e| e.path == "docs/sub/file3.bin" && e.size == data(3).len() as u64), "{name} {:?}", l.iter().map(|e| &e.path).collect::<Vec<_>>());
        assert!(l.iter().any(|e| e.path == "docs/sub" && e.is_dir), "{name} synthesized dir");
        if pwd.is_some() && !hdr {
            let r = extract(&f, k, &ExtractOpts { dest: &base.join("bad"), pwd: "", only: None, strip: "", overwrite: Overwrite::Replace, test_only: true }, &Progress::default());
            assert!(matches!(r, Err(ArcError::NeedPassword)), "{name} no pw: {r:?}");
            let r = extract(&f, k, &ExtractOpts { dest: &base.join("bad"), pwd: "wrong", only: None, strip: "", overwrite: Overwrite::Replace, test_only: true }, &Progress::default());
            assert!(matches!(r, Err(ArcError::WrongPassword)), "{name} bad pw: {r:?}");
        }
        // full extract
        let d = base.join(format!("x_{name}"));
        let p = Progress::default();
        extract(&f, k, &ExtractOpts { dest: &d, pwd: pw, only: None, strip: "", overwrite: Overwrite::Replace, test_only: false }, &p).unwrap_or_else(|e| panic!("{name} extract {e}"));
        for i in 0..4 { assert_eq!(std::fs::read(d.join(format!("docs/sub/file{i}.bin"))).unwrap(), data(i), "{name} file{i}"); }
        assert_eq!(std::fs::read(d.join("top.txt")).unwrap(), b"top level");
        assert!((p.fraction() - 1.0).abs() < 1e-6, "{name} progress {}", p.fraction());
        // partial extract of a sub-folder with strip (solid needs sink path)
        let d2 = base.join(format!("y_{name}"));
        let only = vec!["docs/sub".to_string()];
        extract(&f, k, &ExtractOpts { dest: &d2, pwd: pw, only: Some(&only), strip: "docs", overwrite: Overwrite::Replace, test_only: false }, &Progress::default()).unwrap_or_else(|e| panic!("{name} partial {e}"));
        assert!(d2.join("sub/file2.bin").exists() && !d2.join("top.txt").exists() && !d2.join("readme.txt").exists(), "{name} partial");
        // overwrite = keep both
        extract(&f, k, &ExtractOpts { dest: &d2, pwd: pw, only: Some(&only), strip: "docs", overwrite: Overwrite::Rename, test_only: false }, &Progress::default()).unwrap();
        assert!(d2.join("sub/file2 (1).bin").exists(), "{name} rename");
        // test
        extract(&f, k, &ExtractOpts { dest: &d, pwd: pw, only: None, strip: "", overwrite: Overwrite::Replace, test_only: true }, &Progress::default()).unwrap_or_else(|e| panic!("{name} test {e}"));
        // cancel
        let p = Progress::default(); p.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        let r = extract(&f, k, &ExtractOpts { dest: &base.join(format!("c_{name}")), pwd: pw, only: None, strip: "", overwrite: Overwrite::Replace, test_only: false }, &p);
        assert!(matches!(r, Err(ArcError::Cancelled)), "{name} cancel {r:?}");
        println!("{name}: ok ({} entries, {} bytes)", l.len(), std::fs::metadata(&f).unwrap().len());
    }
    // corrupt archive gives a clean error, not a panic
    let mut bytes = std::fs::read(base.join("rar5.rar")).unwrap();
    let n = bytes.len(); for b in &mut bytes[n/2..n/2+64] { *b ^= 0x55; }
    std::fs::write(base.join("bad.rar"), &bytes).unwrap();
    let r = extract(&base.join("bad.rar"), Kind::Rar, &ExtractOpts { dest: &base.join("badx"), pwd: "", only: None, strip: "", overwrite: Overwrite::Replace, test_only: true }, &Progress::default());
    assert!(r.is_err(), "corrupt archive should fail");
    println!("corrupt: {}", r.unwrap_err());
}
