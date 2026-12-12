//! Streaming ECM v1 reader. Format reference: Neill Corlett's ECM documentation/decoder.
//! Sector coding uses the CD-ROM EDC polynomial and Reed-Solomon P/Q geometry.
use super::*;
use std::io::{Error,ErrorKind,Cursor};
fn invalid(s:&str)->Error {Error::new(ErrorKind::InvalidData,s)}
fn byte(r:&mut impl Read)->io::Result<u8>{let mut b=[0];r.read_exact(&mut b)?;Ok(b[0])}
fn record(r:&mut impl Read)->io::Result<Option<(u8,u32)>>{
    let mut b=byte(r)?;let kind=b&3;let mut count=((b>>2)&31) as u64;let mut shift=5;
    while b&128!=0 {if shift>26 {return Err(invalid("ECM record length overflow"));}b=byte(r)?;count|=((b&127) as u64)<<shift;shift+=7;}
    if count==u32::MAX as u64 {return Ok(None);}
    if count>=0x7fff_ffff {return Err(invalid("Invalid ECM record length"));}
    Ok(Some((kind,count as u32+1)))
}
fn edc(mut crc:u32,data:&[u8])->u32 {
    static TABLE:std::sync::LazyLock<[u32;256]>=std::sync::LazyLock::new(||{let mut table=[0;256];for (i,v)in table.iter_mut().enumerate(){let mut n=i as u32;for _ in 0..8{n=(n>>1)^if n&1!=0{0xd8018001}else{0};}*v=n;}table});
    for &b in data {crc=(crc>>8)^TABLE[((crc^b as u32)&255)as usize];}crc
}
fn double(n:u8)->u8{((n as u16*2)^if n&128!=0 {0x11d}else{0}) as u8}
fn parity(sector:&mut [u8;2352],columns:usize,rows:usize,stride:usize,step:usize,dest:usize){
    static INVERSE:std::sync::LazyLock<[u8;256]>=std::sync::LazyLock::new(||{let mut t=[0;256];for x in 0..256{t[(x as u8^double(x as u8))as usize]=x as u8;}t});let inverse=&*INVERSE;
    for column in 0..columns {
        let mut at=(column/2)*stride+column%2;let mut accum=0u8;let mut xor=0u8;
        for _ in 0..rows {let value=sector[12+at];xor^=value;accum=double(accum^value);at=(at+step)%(columns*rows);}
        let a=inverse[(double(accum)^xor) as usize];sector[dest+column]=a;sector[dest+columns+column]=a^xor;
    }
}
fn sector(r:&mut impl Read,kind:u8)->io::Result<Vec<u8>>{
    let mut b=[0u8;2352];b[1..11].fill(255);b[15]=if kind==1 {1}else{2};
    match kind {
        1=>{r.read_exact(&mut b[12..15])?;r.read_exact(&mut b[16..2064])?;let c=edc(0,&b[..2064]);b[2064..2068].copy_from_slice(&c.to_le_bytes());},
        2|3=>{let end=if kind==2 {2072}else{2348};r.read_exact(&mut b[20..end])?;b.copy_within(20..24,16);let c=edc(0,&b[16..end]);b[end..end+4].copy_from_slice(&c.to_le_bytes());},
        _=>return Err(invalid("Invalid ECM sector"))
    }
    if kind!=3 {
        let addr:[u8;4]=b[12..16].try_into().unwrap();if kind==2 {b[12..16].fill(0);}
        parity(&mut b,86,24,2,86,2076);parity(&mut b,52,43,86,88,2248);
        if kind==2 {b[12..16].copy_from_slice(&addr);}
    }
    Ok(b[if kind==1 {0}else{16}..].to_vec())
}
struct Decoder<R:Read>{inner:R,kind:u8,left:u32,pending:Cursor<Vec<u8>>,crc:u32,done:bool}
impl<R:Read> Decoder<R>{fn new(mut inner:R)->io::Result<Self>{let mut magic=[0;4];inner.read_exact(&mut magic)?;if &magic!=b"ECM\0" {return Err(invalid("Not an ECM file"));}Ok(Self{inner,kind:0,left:0,pending:Cursor::new(vec![]),crc:0,done:false})}}
impl<R:Read> Read for Decoder<R>{fn read(&mut self,out:&mut[u8])->io::Result<usize>{
    if out.is_empty(){return Ok(0);}
    loop {
        let n=self.pending.read(out)?;if n>0 {return Ok(n);}if self.done{return Ok(0);}
        if self.left==0 {match record(&mut self.inner)? {Some((k,n))=>{self.kind=k;self.left=n;},None=>{let mut c=[0;4];self.inner.read_exact(&mut c)?;if u32::from_le_bytes(c)!=self.crc{return Err(invalid("ECM checksum mismatch"));}self.done=true;return Ok(0);}}}
        let bytes=if self.kind==0 {let n=self.left.min(65536);self.left-=n;let mut b=vec![0;n as usize];self.inner.read_exact(&mut b)?;b}else{self.left-=1;sector(&mut self.inner,self.kind)?};
        self.crc=edc(self.crc,&bytes);self.pending=Cursor::new(bytes);
    }
}}
pub fn walk(path:&Path,want:&dyn Fn(&Entry)->bool,visit:&mut Visit)->Res<()> {
    let mut f=BufReader::new(open(path)?);let len=f.seek(SeekFrom::End(0))?;f.seek(SeekFrom::Start(0))?;let mut magic=[0;4];f.read_exact(&mut magic)?;if &magic!=b"ECM\0"{return Err(bad("Not an ECM file"));}
    let mut size=0u64;
    while let Some((kind,n))=record(&mut f)? {
        let stored=n as u64*match kind {0=>1,1=>2051,2=>2052,_=>2328};
        let decoded=n as u64*match kind {0=>1,1=>2352,_=>2336};
        let next=f.stream_position()?.checked_add(stored).ok_or_else(||bad("ECM offset overflow"))?;
        if next>len.saturating_sub(4){return Err(bad("Truncated ECM record"));}f.seek(SeekFrom::Start(next))?;size=size.checked_add(decoded).ok_or_else(||bad("ECM size overflow"))?;
    }
    let mut checksum=[0;4];f.read_exact(&mut checksum)?;if f.stream_position()?!=len{return Err(bad("Trailing data after ECM checksum"));}
    let name=path.file_name().unwrap_or_default().to_string_lossy();let name=name.get(..name.len().saturating_sub(4)).unwrap_or("disc.bin");
    let e=file_entry(crate::archive::clean_path(if name.is_empty(){"disc.bin"}else{name}),size,Some(len),None);
    if want(&e){let mut r=Decoder::new(BufReader::new(open(path)?))?;visit(&e,Some(&mut r))?;}else{visit(&e,None)?;}Ok(())
}
#[cfg(test)]mod tests{
 use super::*;
 fn header(kind:u8,count:u32)->Vec<u8>{let mut n=count;let mut b=vec![kind|((n&31) as u8)<<2];n>>=5;while n!=0 {let last=b.len()-1;b[last]|=128;b.push((n&127) as u8);n>>=7;}b}
 #[test]fn literal_checksum_and_corruption(){let payload=b"123456789";let mut e=b"ECM\0".to_vec();e.extend(header(0,8));e.extend(payload);e.extend(header(0,u32::MAX));e.extend(edc(0,payload).to_le_bytes());let mut out=vec![];Decoder::new(Cursor::new(&e)).unwrap().read_to_end(&mut out).unwrap();assert_eq!(out,payload);*e.last_mut().unwrap()^=1;assert!(Decoder::new(Cursor::new(e)).unwrap().read_to_end(&mut vec![]).is_err());assert!(record(&mut Cursor::new([255;8])).is_err());}
 #[test]fn sector_modes_and_bounds(){for k in 1..=3 {let n=match k {1=>2051,2=>2052,_=>2328};let data=vec![0;n];let b=sector(&mut Cursor::new(&data),k).unwrap();assert_eq!(b.len(),if k==1 {2352}else{2336});if k==1{assert_eq!(&b[1..11],&[255;10]);assert_eq!(b[15],1);}else{assert_eq!(&b[..8],&[0;8]);}assert!(sector(&mut Cursor::new(&data[..n-1]),k).is_err());}}
}
