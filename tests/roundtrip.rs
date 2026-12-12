use arcbox::archive::*;
use std::path::PathBuf;
#[test]
fn roundtrip() {
    let base = std::env::temp_dir().join("arcbox_rt"); let _ = std::fs::remove_dir_all(&base);
    let src = base.join("src/folder"); std::fs::create_dir_all(src.join("sub")).unwrap();
    std::fs::write(src.join("a.txt"), "hello world ".repeat(1000)).unwrap();
    std::fs::write(src.join("sub/b.bin"), (0..200000u32).map(|i| (i*7 % 251) as u8).collect::<Vec<_>>()).unwrap();
    let single = base.join("src/one.txt"); std::fs::write(&single, "single file").unwrap();
    for f in Format::ALL {
        for pwd in ["", "secret"] {
            if !pwd.is_empty() && !f.supports_password() { continue; }
            let srcs: Vec<PathBuf> = if f.single_file() { vec![single.clone()] } else { vec![src.clone()] };
            let out = base.join(format!("out{}.{}", if pwd.is_empty(){""}else{"_pw"}, f.ext()));
            let p = Progress::default();
            compress(&srcs, &out, f, 3, pwd, true, &p).unwrap_or_else(|e| panic!("{f:?} compress {e}"));
            let k = detect(&out).unwrap();
            let l = list(&out, k, pwd).unwrap_or_else(|e| panic!("{f:?} list {e}"));
            let dest = base.join(format!("x_{}_{}", f.ext(), pwd));
            if !pwd.is_empty() && f == Format::Zip {
                let r = extract(&out, k, &ExtractOpts{dest:&dest,pwd:"",only:None,strip:"",overwrite:Overwrite::Replace,test_only:true}, &Progress::default());
                assert!(matches!(r, Err(ArcError::NeedPassword)), "{r:?}");
                let r = extract(&out, k, &ExtractOpts{dest:&dest,pwd:"bad",only:None,strip:"",overwrite:Overwrite::Replace,test_only:true}, &Progress::default());
                assert!(matches!(r, Err(ArcError::WrongPassword)), "zip bad pw {r:?}");
            }
            if !pwd.is_empty() && f == Format::SevenZ {
                let r = list(&out, k, "");
                println!("7z list without pw: {:?}", r.as_ref().map(|v| v.len()).map_err(|e| e.to_string()));
            }
            let p = Progress::default();
            extract(&out, k, &ExtractOpts{dest:&dest,pwd,only:None,strip:"",overwrite:Overwrite::Replace,test_only:false}, &p).unwrap_or_else(|e| panic!("{f:?} extract {e}"));
            if f.single_file() {
                assert_eq!(std::fs::read_to_string(dest.join("out").to_string_lossy().to_string()+"").ok().or_else(|| std::fs::read_dir(&dest).unwrap().next().map(|e| std::fs::read_to_string(e.unwrap().path()).unwrap())).unwrap(), "single file");
            } else {
                assert_eq!(std::fs::read(dest.join("folder/sub/b.bin")).unwrap(), std::fs::read(src.join("sub/b.bin")).unwrap(), "{f:?}");
                assert!(l.iter().any(|e| e.path == "folder/sub/b.bin"), "{f:?} {:?}", l.iter().map(|e|&e.path).collect::<Vec<_>>());
                // partial extract of sub-folder with strip
                let d2 = base.join(format!("y_{}_{}", f.ext(), pwd));
                let only = vec!["folder/sub".to_string()];
                extract(&out, k, &ExtractOpts{dest:&d2,pwd,only:Some(&only),strip:"folder",overwrite:Overwrite::Replace,test_only:false}, &Progress::default()).unwrap();
                assert!(d2.join("sub/b.bin").exists() && !d2.join("a.txt").exists(), "{f:?} partial");
            }
            println!("{:?} pw={} ok size={} frac={}", f, pwd, std::fs::metadata(&out).unwrap().len(), p.fraction());
        }
    }
}
