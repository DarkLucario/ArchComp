use arcbox::archive::*;
#[test]
#[ignore]
fn bench() {
    let base = std::env::temp_dir().join("arcbox_rarb"); let _ = std::fs::remove_dir_all(&base); std::fs::create_dir_all(&base).unwrap();
    let text: Vec<u8> = (0..60_000_000u64).map(|k| b"the quick brown fox jumps over the lazy dog 0123456789\n"[(k % 55) as usize] ^ ((k / 997 % 3) as u8)).collect();
    let mut b = rars::Builder::new(rars::ArchiveVersion::Rar50).solid(true);
    b.add_bytes(b"big.txt".to_vec(), text.clone(), None, None).unwrap();
    let f = base.join("big.rar"); std::fs::write(&f, b.to_bytes().unwrap()).unwrap();
    let t = std::time::Instant::now();
    extract(&f, Kind::Rar, &ExtractOpts { dest: &base.join("o"), pwd: "", only: None, strip: "", overwrite: Overwrite::Replace, test_only: false }, &Progress::default()).unwrap();
    let el = t.elapsed();
    assert_eq!(std::fs::read(base.join("o/big.txt")).unwrap(), text);
    println!("60 MB RAR5 extract: {:?} ({:.0} MB/s), archive {} KB", el, 60.0 / el.as_secs_f64(), std::fs::metadata(&f).unwrap().len() / 1024);
}
