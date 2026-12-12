use arcbox::archive::*;
#[test]
fn bounded_previews_and_compression_methods() {
    let base = std::env::temp_dir().join(format!("arcbox-preview-regression-{}", std::process::id()));
    std::fs::create_dir_all(&base).unwrap();
    let src = base.join("sample.txt"); let bytes = b"Archive preview must match the original";
    std::fs::write(&src, bytes).unwrap();
    for method in [0,1,3,4,5] {
        METHOD_7Z.store(method, std::sync::atomic::Ordering::Relaxed);
        PARALLELISM.store(2, std::sync::atomic::Ordering::Relaxed);
        for format in [Format::Zip,Format::SevenZ,Format::TarGz] {
            let output = base.join(format!("mode{method}.{}",format.ext()));
            compress(&[src.clone()], &output, format, 2, "", true, &Progress::default()).unwrap();
            let kind = detect(&output).unwrap();
            assert_eq!(read_small_entry(&output,kind,"sample.txt","",1024).unwrap(),bytes);
            assert!(read_small_entry(&output,kind,"sample.txt","",8).is_err());
            assert!(read_small_entry(&output,kind,"missing.txt","",1024).is_err());
        }
    }
    METHOD_7Z.store(1, std::sync::atomic::Ordering::Relaxed);
    let _ = std::fs::remove_dir_all(&base);
}
