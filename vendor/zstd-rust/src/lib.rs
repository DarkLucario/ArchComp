//! Minimal sevenz-rust2-compatible API backed solely by Rust ruzstd.
//! Compression is staged on disk to preserve a single frame and bounded RAM use.
use std::{io::{self,Read,Write,BufReader,Seek,SeekFrom},fs::{File,OpenOptions},path::PathBuf,sync::{OnceLock,atomic::{AtomicU64,Ordering}},marker::PhantomData};
static CACHE:OnceLock<PathBuf>=OnceLock::new();static NEXT:AtomicU64=AtomicU64::new(0);
pub fn set_cache_dir(path:PathBuf){let _=CACHE.set(path);}
pub mod zstd_safe {pub const VERSION_MAJOR:u32=1;pub const VERSION_MINOR:u32=0;}
pub struct Encoder<'a,W:Write>{out:Option<W>,temp:Option<File>,path:PathBuf,_life:PhantomData<&'a ()>}
impl<W:Write> Encoder<'static,W>{pub fn new(out:W,_level:i32)->io::Result<Self>{let dir=CACHE.get().cloned().unwrap_or_else(std::env::temp_dir);std::fs::create_dir_all(&dir)?;let path=dir.join(format!("archbox-zstd-{}-{}.tmp",std::process::id(),NEXT.fetch_add(1,Ordering::Relaxed)));let temp=OpenOptions::new().read(true).write(true).create_new(true).open(&path)?;Ok(Self{out:Some(out),temp:Some(temp),path,_life:PhantomData})}}
impl<W:Write> Write for Encoder<'_,W>{fn write(&mut self,b:&[u8])->io::Result<usize>{self.temp.as_mut().unwrap().write(b)}fn flush(&mut self)->io::Result<()>{self.temp.as_mut().unwrap().flush()}}
impl<W:Write> Encoder<'_,W>{pub fn finish(mut self)->io::Result<W>{self.temp.as_mut().unwrap().flush()?;self.temp.as_mut().unwrap().seek(SeekFrom::Start(0))?;let mut out=self.out.take().unwrap();let result=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||ruzstd::encoding::compress(BufReader::new(self.temp.as_mut().unwrap()),&mut out,ruzstd::encoding::CompressionLevel::Fastest)));if result.is_err(){return Err(io::Error::other("Rust ZSTD encoder failed"));}out.flush()?;Ok(out)}}
impl<W:Write> Drop for Encoder<'_,W>{fn drop(&mut self){drop(self.temp.take());let _=std::fs::remove_file(&self.path);}}
pub struct Decoder<'a,R:Read>{inner:ruzstd::decoding::StreamingDecoder<R,ruzstd::decoding::FrameDecoder>,_life:PhantomData<&'a ()>}
impl<R:Read> Decoder<'static,BufReader<R>>{pub fn new(r:R)->io::Result<Self>{Ok(Self{inner:ruzstd::decoding::StreamingDecoder::new(BufReader::new(r)).map_err(io::Error::other)?,_life:PhantomData})}}
impl<R:Read> Read for Decoder<'_,R>{fn read(&mut self,b:&mut[u8])->io::Result<usize>{self.inner.read(b)}}
