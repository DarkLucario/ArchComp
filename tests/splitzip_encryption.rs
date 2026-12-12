use arcbox::archive::*;
use std::{fs,io::{Read,Write},path::Path};
fn put16(b:&mut[u8],p:usize,n:u16){b[p..p+2].copy_from_slice(&n.to_le_bytes());}
fn put32(b:&mut[u8],p:usize,n:u32){b[p..p+4].copy_from_slice(&n.to_le_bytes());}
fn get16(b:&[u8],p:usize)->u16{u16::from_le_bytes(b[p..p+2].try_into().unwrap())}
fn get32(b:&[u8],p:usize)->u32{u32::from_le_bytes(b[p..p+4].try_into().unwrap())}
fn fixture(base:&Path){
 let file=fs::File::create(base.join("source.zip")).unwrap();let mut writer=zip::ZipWriter::new(file);
 for(i,text)in ["first payload","second payload"].iter().enumerate(){writer.start_file(format!("item{i}.txt"),zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored)).unwrap();writer.write_all(text.as_bytes()).unwrap();}writer.finish().unwrap();
 let mut b=fs::read(base.join("source.zip")).unwrap();b.splice(0..0,[0x50,0x4b,7,8]);
 let end=b.len()-22;let cd=get32(&b,end+16)as usize+4;
 // The first disk holds the first header and part of its data; the second includes the other local header.
 let cuts=[0,48,cd,b.len()];let mut pos=cd;
 for _ in 0..2{let local=get32(&b,pos+42)as usize+4;let disk=if local>=cuts[1]{1}else{0};put16(&mut b,pos+34,disk as u16);put32(&mut b,pos+42,(local-cuts[disk])as u32);pos+=46+get16(&b,pos+28)as usize+get16(&b,pos+30)as usize+get16(&b,pos+32)as usize;}
 put16(&mut b,end+4,2);put16(&mut b,end+6,2);put32(&mut b,end+16,0);
 for(i,ext)in ["z01","z02","zip"].iter().enumerate(){fs::write(base.join(format!("split.{ext}")),&b[cuts[i]..cuts[i+1]]).unwrap();}
}
#[test]
fn traditional_zip_from_any_part_and_missing_volume(){
 let base=std::env::temp_dir().join(format!("arcbox-traditional-{}",std::process::id()));fs::create_dir_all(&base).unwrap();fixture(&base);
 for ext in ["z01","z02","zip"]{let file=base.join(format!("split.{ext}"));assert_eq!(detect_name(&file.to_string_lossy()),Some(Kind::Zip));let entries=list(&file,Kind::Zip,"").unwrap();assert_eq!(entries.len(),2);let first=first_volume(&file);assert_eq!(read_small_entry(&first,Kind::Zip,"item1.txt","",100).unwrap(),b"second payload");let dest=base.join(ext);fs::create_dir_all(&dest).unwrap();extract(&file,Kind::Zip,&ExtractOpts{dest:&dest,pwd:"",only:None,strip:"",overwrite:Overwrite::Replace,test_only:false},&Progress::default()).unwrap();assert_eq!(fs::read(dest.join("item0.txt")).unwrap(),b"first payload");}
 fs::remove_file(base.join("split.z02")).unwrap();assert!(list(&base.join("split.zip"),Kind::Zip,"").unwrap_err().to_string().contains("Missing ZIP volume"));
}
#[test]
fn zipcrypto_and_independent_header_encryption(){
 let base=std::env::temp_dir().join(format!("arcbox-encryption-{}",std::process::id()));fs::create_dir_all(&base).unwrap();let file=base.join("secret.txt");fs::write(&file,"private payload").unwrap();
 let output=base.join("legacy.zip");compress_with_options(&[file.clone()],&output,Format::Zip,2,"test password",false,EncryptionOptions{zip_legacy:true,encrypt_names:false},&Progress::default()).unwrap();
 let mut zip=zip::ZipArchive::new(fs::File::open(&output).unwrap()).unwrap();let mut entry=zip.by_index_decrypt(0,b"test password").unwrap();let mut bytes=String::new();entry.read_to_string(&mut bytes).unwrap();assert_eq!(bytes,"private payload");
 for encrypted in [false,true]{let output=base.join(format!("headers-{encrypted}.7z"));compress_with_options(&[file.clone()],&output,Format::SevenZ,2,"test password",true,EncryptionOptions{zip_legacy:false,encrypt_names:encrypted},&Progress::default()).unwrap();let result=list(&output,Kind::SevenZ,"");assert_eq!(result.is_err(),encrypted);assert_eq!(read_small_entry(&output,Kind::SevenZ,"secret.txt","test password",100).unwrap(),b"private payload");}
}
