use std::{io::Cursor,sync::{Arc,atomic::AtomicBool}};
use sevenz_rust2::{*,encoder_options::*};
fn main() {
 let dest=std::env::args().nth(1).expect("output directory");
 std::fs::create_dir_all(&dest).unwrap();
 let data:Vec<u8>=(0..250000).map(|i|((i*17+i/111)%251) as u8).collect();
 for level in [1,5,10] {for solid in [false,true] {for encrypted in [false,true] {for names in [false,true] {
  let mut w=ArchiveWriter::new(Cursor::new(Vec::new())).unwrap();
  let mut methods=vec![];
  if encrypted {methods.push(AesEncoderOptions::new(Password::new("test-password")).into());}
  let mut options=FastLzma2Options::new(level,4);
  options.cancellation=Arc::new(AtomicBool::new(false));
  methods.push(options.into()); w.set_content_methods(methods);w.set_encrypt_header(encrypted&&names);
  let entries:Vec<_>=["sample.bin","unicode-資料.txt","empty"].iter().map(|n|{ArchiveEntry::new_file(n)}).collect();
  let payloads=vec![data.clone(),b"hello archive".to_vec(),vec![]];
  if solid {w.push_archive_entries(entries,payloads.iter().map(|d|SourceReader::new(Cursor::new(d))).collect()).unwrap();}
  else {for(e,d)in entries.into_iter().zip(&payloads){w.push_archive_entry(e,Some(Cursor::new(d))).unwrap();}}
  let bytes=w.finish().unwrap().into_inner();
  std::fs::write(format!("{dest}/fl2-{level}-{solid}-{encrypted}-{names}.7z"),&bytes).unwrap();
  let mut r=ArchiveReader::new(Cursor::new(bytes),Password::new(if encrypted{"test-password"}else{""})).unwrap();
  let mut index=0;
  r.for_each_entries(|entry,reader|{let mut result=vec![];reader.read_to_end(&mut result)?;let n=match entry.name.as_str(){"sample.bin"=>0,"unicode-資料.txt"=>1,"empty"=>2,_=>panic!("unexpected entry")};assert!(result==payloads[n],"payload mismatch: {}",entry.name);index+=1;Ok(true)}).unwrap();
  assert_eq!(index,3);
 }}}}
 println!("24 FastLZMA2 7z archives passed: levels 1/5/10, solid/non-solid, AES, header encryption, Unicode and empty files");
}
