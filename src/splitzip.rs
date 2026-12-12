//! Traditional PKZIP split sets. Present one normalized seekable view without changing source files.
use std::{fs,io::{self,Read,Seek,SeekFrom},path::{Path,PathBuf}};
fn bad(message: &str)->io::Error { io::Error::new(io::ErrorKind::InvalidData,message) }
pub fn is_part(name:&str)->bool { let e=name.rsplit('.').next().unwrap_or(""); e.len()>=3 && e.starts_with(['z','Z']) && e[1..].bytes().all(|b|b.is_ascii_digit()) }
fn base(path:&Path)->PathBuf { path.with_extension("") }
fn sibling(path:&Path,ext:&str)->Option<PathBuf> { let p=path.with_extension(ext); if p.is_file(){Some(p)}else{let p=path.with_extension(ext.to_ascii_uppercase());p.is_file().then_some(p)} }
pub fn has_parts(path:&Path)->bool { sibling(&base(path),"z01").is_some() }
pub fn parts(path:&Path)->io::Result<Vec<PathBuf>> {
    let name=path.file_name().unwrap_or_default().to_string_lossy();
    if !is_part(&name) && !has_parts(path) { return Ok(vec![path.into()]); }
    let base=base(path); let final_part=sibling(&base,"zip").ok_or_else(||bad("Missing final .zip volume"))?;
    let mut final_file=fs::File::open(&final_part)?;
    let (tail,_) = tail(&mut final_file)?;
    let end=find_eocd(&tail)?;
    let last=u16le(&tail,end+4) as usize;
    if last==0xffff { return Err(bad("Split ZIP64 disk counts above 65534 are unsupported")); }
    if last==0 { return Err(bad("Split ZIP has an invalid disk count")); }
    let mut result=Vec::with_capacity(last+1);
    for number in 1..=last { result.push(sibling(&base,&format!("z{number:02}")).ok_or_else(||bad(&format!("Missing ZIP volume .z{number:02}")))?); }
    result.push(final_part); Ok(result)
}
fn u16le(b:&[u8],p:usize)->u16 { u16::from_le_bytes(b[p..p+2].try_into().unwrap()) }
fn u32le(b:&[u8],p:usize)->u32 { u32::from_le_bytes(b[p..p+4].try_into().unwrap()) }
fn u64le(b:&[u8],p:usize)->u64 { u64::from_le_bytes(b[p..p+8].try_into().unwrap()) }
fn tail<R:Read+Seek>(r:&mut R)->io::Result<(Vec<u8>,u64)> { let len=r.seek(SeekFrom::End(0))?; let start=len.saturating_sub(65557);r.seek(SeekFrom::Start(start))?; let mut b=Vec::new();r.read_to_end(&mut b)?;Ok((b,start)) }
fn find_eocd(b:&[u8])->io::Result<usize> { if b.len()<22{return Err(bad("ZIP end record is missing"));} (0..=b.len()-22).rev().find(|&i|b[i..i+4]==[0x50,0x4b,5,6] && i+22+u16le(b,i+20) as usize==b.len()).ok_or_else(||bad("ZIP end record is missing or truncated")) }
fn absolute(offsets:&[u64],disk:u32,relative:u64)->io::Result<u64> { offsets.get(disk as usize).ok_or_else(||bad("A ZIP volume is missing"))?.checked_add(relative).ok_or_else(||bad("ZIP offset overflow")) }
fn read_at<R:Read+Seek>(r:&mut R,offset:u64,size:usize)->io::Result<Vec<u8>> {r.seek(SeekFrom::Start(offset))?;let mut b=vec![0;size];r.read_exact(&mut b)?;Ok(b)}

/// Append a canonical ZIP64 directory to the virtual stream. This also handles
/// local offsets beyond 4 GB without copying archive payloads into memory.
pub fn normalize<R:Read+Seek>(r:&mut R,offsets:&[u64])->io::Result<Vec<u8>> {
    let (end_data,start)=tail(r)?;let e=find_eocd(&end_data)?;let eo=start+e as u64;
    let physical_len=start+end_data.len() as u64;let disk=u16le(&end_data,e+4) as u32;
    if offsets.len()==1&&disk==0{return Ok(vec![]);}
    if disk as usize+1!=offsets.len(){return Err(bad("ZIP volume count does not match its end record"));}
    let cd_disk=u16le(&end_data,e+6) as u32;let mut entries=u16le(&end_data,e+10) as u64;
    let relative=u32le(&end_data,e+16) as u64;
    let mut cd=if cd_disk==0xffff||relative==0xffffffff{0}else{absolute(offsets,cd_disk,relative)?};
    if entries==0xffff||relative==0xffffffff||cd_disk==0xffff {
        if eo<20{return Err(bad("ZIP64 locator is missing"));}
        let locator=read_at(r,eo-20,20)?;if &locator[..4]!=b"PK\x06\x07"{return Err(bad("ZIP64 locator is missing"));}
        let at=absolute(offsets,u32le(&locator,4),u64le(&locator,8))?;let record=read_at(r,at,56)?;
        if &record[..4]!=b"PK\x06\x06"{return Err(bad("Invalid ZIP64 end record"));}
        entries=u64le(&record,32);cd=absolute(offsets,u32le(&record,20),u64le(&record,48))?;
    }
    if entries>2_000_000{return Err(bad("Too many ZIP entries"));}
    let mut output=Vec::new();let mut position=cd;
    for _ in 0..entries {
        let mut header=read_at(r,position,46)?;if &header[..4]!=b"PK\x01\x02"{return Err(bad("Invalid split ZIP directory"));}
        let name_len=u16le(&header,28) as usize;let extra_len=u16le(&header,30) as usize;let comment_len=u16le(&header,32) as usize;
        let payload=read_at(r,position+46,name_len+extra_len+comment_len)?;
        let extra=&payload[name_len..name_len+extra_len];
        let mut part=u16le(&header,34) as u32;let mut local=u32le(&header,42) as u64;
        let mut unc64=None;let mut comp64=None;let mut offset_found=local!=0xffffffff;let mut disk_found=part!=0xffff;
        let mut preserved=Vec::new();let mut cursor=0;
        while cursor<extra.len(){
            if cursor+4>extra.len(){return Err(bad("Truncated ZIP extra field"));}
            let id=u16le(extra,cursor);let size=u16le(extra,cursor+2) as usize;let end=cursor+4+size;
            if end>extra.len(){return Err(bad("Truncated ZIP extra field"));}
            if id==1 {
                let mut p=cursor+4;
                if u32le(&header,24)==0xffffffff{if p+8>end{return Err(bad("Missing ZIP64 size"));}unc64=Some(u64le(extra,p));p+=8;}
                if u32le(&header,20)==0xffffffff{if p+8>end{return Err(bad("Missing ZIP64 compressed size"));}comp64=Some(u64le(extra,p));p+=8;}
                if local==0xffffffff{if p+8>end{return Err(bad("Missing ZIP64 local offset"));}local=u64le(extra,p);offset_found=true;p+=8;}
                if part==0xffff{if p+4>end{return Err(bad("Missing ZIP64 disk"));}part=u32le(extra,p);disk_found=true;}
            }else{preserved.extend_from_slice(&extra[cursor..end]);}
            cursor=end;
        }
        if !offset_found||!disk_found||(u32le(&header,24)==0xffffffff&&unc64.is_none())||(u32le(&header,20)==0xffffffff&&comp64.is_none()){return Err(bad("Missing ZIP64 extra field"));}
        let absolute=absolute(offsets,part,local)?;let mut zip64=Vec::new();
        if let Some(n)=unc64{zip64.extend(n.to_le_bytes());}if let Some(n)=comp64{zip64.extend(n.to_le_bytes());}zip64.extend(absolute.to_le_bytes());
        preserved.extend(1u16.to_le_bytes());preserved.extend((zip64.len() as u16).to_le_bytes());preserved.extend(zip64);
        let length=u16::try_from(preserved.len()).map_err(|_|bad("ZIP extra field is too large"))?;
        header[30..32].copy_from_slice(&length.to_le_bytes());header[34..36].fill(0);header[42..46].fill(255);
        let needed=u16le(&header,6).max(45);header[6..8].copy_from_slice(&needed.to_le_bytes());
        output.extend(header);output.extend_from_slice(&payload[..name_len]);output.extend(preserved);output.extend_from_slice(&payload[name_len+extra_len..]);
        if output.len()>128<<20{return Err(bad("ZIP directory exceeds the 128 MB metadata limit"));}
        position=position.checked_add((46+name_len+extra_len+comment_len) as u64).ok_or_else(||bad("ZIP directory offset overflow"))?;
    }
    let directory_len=output.len() as u64;let zip64_at=physical_len+directory_len;
    output.extend_from_slice(b"PK\x06\x06");output.extend(44u64.to_le_bytes());output.extend(45u16.to_le_bytes());output.extend(45u16.to_le_bytes());output.extend(0u32.to_le_bytes());output.extend(0u32.to_le_bytes());output.extend(entries.to_le_bytes());output.extend(entries.to_le_bytes());output.extend(directory_len.to_le_bytes());output.extend(physical_len.to_le_bytes());
    output.extend_from_slice(b"PK\x06\x07");output.extend(0u32.to_le_bytes());output.extend(zip64_at.to_le_bytes());output.extend(1u32.to_le_bytes());
    let mut end=end_data[e..e+22].to_vec();end[4..8].fill(0);
    let count=(entries.min(65535) as u16).to_le_bytes();end[8..10].copy_from_slice(&count);end[10..12].copy_from_slice(&count);
    end[12..16].copy_from_slice(&(directory_len.min(u32::MAX as u64) as u32).to_le_bytes());end[16..20].copy_from_slice(&(physical_len.min(u32::MAX as u64) as u32).to_le_bytes());
    output.extend(end);output.extend_from_slice(&end_data[e+22..]);Ok(output)
}
#[cfg(test)]
mod tests {
 use super::*;
 struct Sparse {pos:u64,len:u64,regions:Vec<(u64,Vec<u8>)>}
 impl Read for Sparse {fn read(&mut self,out:&mut[u8])->io::Result<usize>{let count=(self.len.saturating_sub(self.pos)).min(out.len() as u64)as usize;out[..count].fill(0);for(at,data)in &self.regions{let start=self.pos.max(*at);let end=(self.pos+count as u64).min(*at+data.len()as u64);if start<end{out[(start-self.pos)as usize..(end-self.pos)as usize].copy_from_slice(&data[(start-at)as usize..(end-at)as usize]);}}self.pos+=count as u64;Ok(count)}}
 impl Seek for Sparse {fn seek(&mut self,to:SeekFrom)->io::Result<u64>{let next=match to{SeekFrom::Start(n)=>n as i128,SeekFrom::Current(n)=>self.pos as i128+n as i128,SeekFrom::End(n)=>self.len as i128+n as i128};if next<0||next>u64::MAX as i128{return Err(bad("Bad test seek"));}self.pos=next as u64;Ok(self.pos)}}
 #[test]
 fn split_entries_beyond_four_gigabytes_need_no_payload_buffer(){
  use std::io::Write;
  let mut zip=zip::ZipWriter::new(io::Cursor::new(Vec::new()));
  zip.start_file("big-offset.txt",zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored)).unwrap();zip.write_all(b"small payload at a large offset").unwrap();
  let mut bytes=zip.finish().unwrap().into_inner();let end=bytes.len()-22;bytes[end+4..end+6].copy_from_slice(&1u16.to_le_bytes());bytes[end+6..end+8].copy_from_slice(&1u16.to_le_bytes());
  let cd=u32le(&bytes,end+16)as usize;bytes[cd+34..cd+36].copy_from_slice(&1u16.to_le_bytes());
  let padding=u32::MAX as u64+4096;
  let mut file=Sparse{pos:0,len:padding+bytes.len()as u64,regions:vec![(padding,bytes)]};
  let extra=normalize(&mut file,&[0,padding]).unwrap();assert!(extra.len()<1024);file.regions.push((file.len,extra.clone()));file.len+=extra.len()as u64;file.pos=0;
  let mut zip=zip::ZipArchive::new(file).unwrap();let mut entry=zip.by_index(0).unwrap();let mut text=String::new();entry.read_to_string(&mut text).unwrap();assert_eq!(text,"small payload at a large offset");
 }
}
