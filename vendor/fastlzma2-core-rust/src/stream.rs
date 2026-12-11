//! Application-facing options and bounded safe-Rust streaming adapter.
use std::{io::{self,Write},sync::{Arc,atomic::AtomicBool}};
use fastlzma2_rust::{encoder::Parameters,stream};
#[derive(Clone,Debug)]
pub struct Options {
    pub level:u32,
    pub threads:u32,
    pub memory_limit:usize,
    pub dictionary_override:Option<u32>,
    pub cancellation:Arc<AtomicBool>,
}
impl Options {
    pub fn new(level:u32,threads:u32)->Self {
        Self {level,threads,memory_limit:512<<20,dictionary_override:None,
            cancellation:Arc::new(AtomicBool::new(false))}
    }
    pub fn dictionary_size(&self)->io::Result<u32> {
        if !(1..=10).contains(&self.level) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput,"FastLZMA2 level must be 1–10"));
        }
        let size=self.dictionary_override.unwrap_or(
            [1,2,2,4,8,16,32,64,64,128][self.level as usize-1]<<20);
        if !(4096..=128<<20).contains(&size) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput,"unsupported FastLZMA2 dictionary size"));
        }
        Ok(size)
    }
    pub fn dictionary_property(&self)->io::Result<u8> {
        let size=self.dictionary_size()?;
        Ok((0u8..=38).find(|&p| ((2|(p as u64&1))<<((p as u64>>1)+11))>=size as u64).unwrap())
    }
    fn stream_options(&self)->io::Result<stream::Options> {
        let dictionary=self.dictionary_size()? as usize;
        if self.threads>16 {return Err(io::Error::new(io::ErrorKind::InvalidInput,"FastLZMA2 threads must be 1–16"));}
        // Own all dictionary/matcher/output buffers. Choose a bounded block
        // before allocating. The container dictionary is a decoder upper bound;
        // memory-constrained operation uses smaller blocks with retained overlap.
        let available=self.memory_limit.checked_sub(12<<20)
            .ok_or_else(||io::Error::new(io::ErrorKind::OutOfMemory,"FastLZMA2 memory limit is too small"))?;
        let total=dictionary.min(available/25)&!3;
        if total<8192 && dictionary>=8192 || total<4096 {
            return Err(io::Error::new(io::ErrorKind::OutOfMemory,"FastLZMA2 memory limit is too small"));
        }
        let overlap=if total>=8192 {(total/4)&!3}else{0};
        let parameters=Parameters::level(self.level).unwrap();
        Ok(stream::Options {block_size:total-overlap,depth:parameters.depth,threads:self.threads as usize,
            memory_limit:self.memory_limit,cancellation:self.cancellation.clone(),
            parameters:Some(parameters),overlap})
    }
}
pub struct Writer<W:Write>(stream::Writer<W>);
impl<W:Write> Writer<W> {
    pub fn new(inner:W,options:Options)->io::Result<Self> {Ok(Self(stream::Writer::new(inner,options.stream_options()?)?))}
    pub fn finish(self)->io::Result<W> {self.0.finish()}
    pub fn worker_count(&self)->usize {self.0.worker_count()}
}
impl<W:Write> Write for Writer<W> {
    fn write(&mut self,bytes:&[u8])->io::Result<usize> {self.0.write(bytes)}
    fn flush(&mut self)->io::Result<()> {self.0.flush()}
}
