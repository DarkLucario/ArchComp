//! Bounded CRAMFS reader. Supports little/big endian, holes and extended/XIP block pointers.
//! On-disk format reference: Linux UAPI cramfs_fs.h. No kernel code is linked.
use super::*;
use std::collections::HashSet;
#[derive(Clone,Copy)]struct Node{mode:u32,size:u32,offset:u64,name_len:usize}
struct Fs<R>{r:R,len:u64,big:bool,flags:u32}
impl<R:Read+Seek> Fs<R>{
 fn bytes(&mut self,off:u64,n:usize)->Res<Vec<u8>>{if off.checked_add(n as u64).filter(|x|*x<=self.len).is_none(){return Err(bad("CRAMFS offset outside image"));}read_at(&mut self.r,off,n)}
 fn word(&self,b:&[u8],o:usize)->u32{if self.big {be32(b,o)}else{le32(b,o)}}
 fn node(&self,b:&[u8])->Node{let a=self.word(b,0);let c=self.word(b,4);let d=self.word(b,8);if self.big{Node{mode:a>>16,size:c>>8,offset:((d&0x3ff_ffff) as u64)*4,name_len:((d>>26)*4)as usize}}else{Node{mode:a&65535,size:c&0xff_ffff,offset:((d>>6)as u64)*4,name_len:((d&63)*4)as usize}}}
 fn file(&mut self,n:Node)->Res<Vec<u8>>{
  let count=(n.size as usize+4095)/4096;let table=self.bytes(n.offset,count*4)?;let mut out=Vec::with_capacity(n.size as usize);let mut previous=n.offset+count as u64*4;
  for k in 0..count {
   let raw=self.word(&table,k*4);let flags=if self.flags&0x800!=0 {raw&0xc000_0000}else{0};let ptr=(raw&!flags)as u64;let direct=flags&0x4000_0000!=0;let plain=flags&0x8000_0000!=0;let size=(n.size as usize-out.len()).min(4096);
   let (start,len)=if direct {let start=ptr*4;if plain {(start,size)}else{let b=self.bytes(start,2)?;let size=if self.big{be16(&b,0)}else{le16(&b,0)}as usize;(start+2,size)}}else{(previous,ptr.checked_sub(previous).ok_or_else(||bad("CRAMFS descending block pointer"))? as usize)};
   if len>8192{return Err(bad("CRAMFS block exceeds maximum size"));}
   if len==0 {out.resize(out.len()+size,0);}else{
    let b=self.bytes(start,len)?;
    let decoded=if plain{b}else{let mut v=vec![];flate2::read::ZlibDecoder::new(&b[..]).take(4097).read_to_end(&mut v)?;v};
    if decoded.len()!=size{return Err(bad("CRAMFS decoded block size mismatch"));}out.extend(decoded);
   }
   previous=start+len as u64;
  }Ok(out)
 }
}
pub fn walk<R:Read+Seek>(r:&mut R,want:&dyn Fn(&Entry)->bool,visit:&mut Visit)->Res<()> {
 let len=r.seek(SeekFrom::End(0))?;let mut fs=Fs{r,len,big:false,flags:0};let mut base=0;let mut h=fs.bytes(0,76)?;
 if le32(&h,0)!=0x28cd3d45 && be32(&h,0)!=0x28cd3d45{base=512;h=fs.bytes(base,76)?;}
 fs.big=be32(&h,0)==0x28cd3d45;if fs.word(&h,0)!=0x28cd3d45{return Err(bad("Not a CRAMFS image"));}fs.flags=fs.word(&h,8);
 if fs.flags&!0x0fff!=0{return Err(bad("Unsupported CRAMFS feature flags"));}
 if &h[16..32]!=b"Compressed ROMFS" && fs.flags&0x200==0{return Err(bad("Invalid CRAMFS signature"));}
 let declared=fs.word(&h,4)as u64;if fs.flags&1!=0 && (declared>len || declared<base+76){return Err(bad("Invalid CRAMFS image length"));}
 if fs.flags&1!=0 {fs.len=declared;}
 let root=fs.node(&h[64..76]);if root.mode&0xf000!=0x4000{return Err(bad("CRAMFS root is not a directory"));}
 let mut stack=vec![(root,String::new(),0u32)];let mut seen=HashSet::new();let mut entries=0;
 while let Some((dir,prefix,depth))=stack.pop(){
  if depth>128 || !seen.insert((dir.offset,dir.size)){return Err(bad("CRAMFS recursive directory"));}
  let bytes=fs.bytes(dir.offset,dir.size as usize)?;let mut p=0;
  while p<bytes.len(){
   if bytes.len()-p<12{return Err(bad("Truncated CRAMFS directory"));}let n=fs.node(&bytes[p..p+12]);let end=p+12+n.name_len;
   if n.name_len==0 || end>bytes.len(){return Err(bad("Invalid CRAMFS filename length"));}
   let raw=&bytes[p+12..end];let endname=raw.iter().position(|x|*x==0).unwrap_or(raw.len());let name=String::from_utf8_lossy(&raw[..endname]);
   if name.is_empty() || name=="." || name==".." || name.contains(['/', '\\']){return Err(bad("Unsafe CRAMFS filename"));}
   let path=if prefix.is_empty(){name.to_string()}else{format!("{prefix}/{name}")};entries+=1;if entries>1_000_000{return Err(bad("Too many CRAMFS entries"));}
   match n.mode&0xf000 {
    0x4000=>{visit(&dir_entry(path.clone(),None),None)?;if n.size>0{stack.push((n,path,depth+1));}},
    0x8000|0xa000=>{let e=file_entry(path,n.size as u64,None,None);
     if want(&e){let bytes=fs.file(n)?;let mut reader=io::Cursor::new(bytes);visit(&e,Some(&mut reader))?;}else{visit(&e,None)?;}
    },
    _=>{} // Devices/FIFOs have no regular file contents.
   }p=end;
  }
 }Ok(())
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn compressed_file_hole_and_corruption(){
  use std::io::Write;let payload=b"cramfs reader";let mut z=flate2::write::ZlibEncoder::new(vec![],flate2::Compression::default());z.write_all(payload).unwrap();let z=z.finish().unwrap();
  let mut b=vec![0;96];let put=|b:&mut Vec<u8>,p:usize,n:u32|b[p..p+4].copy_from_slice(&n.to_le_bytes());
  put(&mut b,0,0x28cd3d45);b[16..32].copy_from_slice(b"Compressed ROMFS");put(&mut b,64,0x41ed);put(&mut b,68,16);put(&mut b,72,(76/4)<<6);put(&mut b,76,0x81a4);put(&mut b,80,payload.len()as u32);put(&mut b,84,((92/4)<<6)|1);b[88..92].copy_from_slice(b"a\0\0\0");put(&mut b,92,96+z.len()as u32);b.extend(z);
  let mut got=vec![];walk(&mut io::Cursor::new(&b),&|_|true,&mut |e,r|{if !e.is_dir{r.unwrap().read_to_end(&mut got)?;}Ok(())}).unwrap();assert_eq!(got,payload);
  b[88]=b'/';assert!(walk(&mut io::Cursor::new(b),&|_|false,&mut |_,_|Ok(())).is_err());
 }
}
