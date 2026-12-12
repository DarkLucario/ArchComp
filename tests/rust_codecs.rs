use arcbox::archive::*;
use std::sync::atomic::Ordering;
#[test]
fn rust_sevenz_methods_with_encryption_and_multiple_files(){
 let root=std::env::temp_dir().join(format!("arcbox-codecs-{}",std::process::id()));std::fs::create_dir_all(&root).unwrap();
 zstd::set_cache_dir(root.join("codec-cache"));
 let a=root.join("large.bin");let bytes:Vec<u8>=(0..400_000usize).map(|i|((i*31+i/503)%251)as u8).collect();std::fs::write(&a,&bytes).unwrap();
 let b=root.join("small.txt");std::fs::write(&b,b"second entry").unwrap();
 for method in [0,1,3,4,5]{METHOD_7Z.store(method,Ordering::Relaxed);
  for password in ["","secret"]{for solid in [false,true]{
   let out=root.join(format!("method-{method}-{}-{solid}.7z",password.len()));
   compress(&[a.clone(),b.clone()],&out,Format::SevenZ,2,password,solid,&Progress::default()).unwrap();
   assert_eq!(read_small_entry(&out,Kind::SevenZ,"large.bin",password,500_000).unwrap(),bytes,"method {method}, solid {solid}");
   assert_eq!(read_small_entry(&out,Kind::SevenZ,"small.txt",password,100).unwrap(),b"second entry");
  }}
 }
 METHOD_7Z.store(2,Ordering::Relaxed);
 let fastlzma=root.join("fastlzma2.7z");
 compress(&[a.clone()],&fastlzma,Format::SevenZ,2,"",false,&Progress::default()).unwrap();
 assert_eq!(read_small_entry(&fastlzma,Kind::SevenZ,"large.bin","",500_000).unwrap(),bytes);
 METHOD_7Z.store(1,Ordering::Relaxed);
}
