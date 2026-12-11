//! Safe, bounded streaming encoder with ordered workers and dictionary overlap.
use crate::{encoder::{encode_segment,Parameters,Strategy}, radix::BuildError};
use std::{collections::VecDeque, io::{self, Write}, sync::{Arc, mpsc,
    atomic::{AtomicBool, Ordering}}, thread::{self, JoinHandle}, time::Duration};

#[derive(Clone, Debug)]
pub struct Options {
    pub block_size: usize,
    pub depth: u16,
    /// Zero chooses up to two available workers.
    pub threads: usize,
    pub memory_limit: usize,
    pub cancellation: Arc<AtomicBool>,
    /// Preset parser parameters; None retains the fast reference configuration.
    pub parameters: Option<Parameters>,
    /// Bytes of dictionary history retained between blocks (rounded to preserve
    /// LZMA position-state alignment). Zero gives independent reset blocks.
    pub overlap: usize,
}
impl Default for Options {
    fn default() -> Self {
        Self { block_size: 1<<20, depth: 16, threads: 0, memory_limit: 256<<20,
            cancellation: Arc::new(AtomicBool::new(false)),parameters:None,overlap:0 }
    }
}
impl Options {
    fn limits(&self) -> io::Result<(usize, usize)> {
        if !(4096..=128<<20).contains(&self.block_size) ||
            !(2..=254).contains(&self.depth) || self.depth%2 != 0 || self.threads>16 || self.overlap>self.block_size/2 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput,"invalid safe encoder options"));
        }
        if let Some(p)=self.parameters {
            if !(2..=254).contains(&p.depth) || p.depth%2!=0 ||
                !(2..=273).contains(&p.fast_length) || !(1..=512).contains(&p.cycles) {
                return Err(io::Error::new(io::ErrorKind::InvalidInput,"invalid parser parameters"));
            }
        }
        let requested=if self.threads==0 {
            thread::available_parallelism().map(|n|n.get()).unwrap_or(1).min(2)
        } else {self.threads};
        // Match records + links + input + output, radix work lists, probabilities,
        // range-buffer allowance and a 2 MiB worker stack. Reserve a full staging
        // block separately. Retained results count against their worker slot.
        let input_size=self.block_size.checked_add(self.overlap).ok_or_else(memory_error)?;
        let per_worker=input_size.checked_mul(24).and_then(|n|n.checked_add(10<<20))
            .ok_or_else(memory_error)?;
        let remaining=self.memory_limit.checked_sub(input_size).ok_or_else(memory_error)?;
        let workers=requested.min(remaining/per_worker);
        if workers==0 {return Err(memory_error());}
        Ok((workers,per_worker-input_size-(2<<20)))
    }
}
fn memory_error()->io::Error {io::Error::new(io::ErrorKind::OutOfMemory,"safe encoder memory limit exceeded")}
fn cancelled()->io::Error {io::Error::other("cancelled")}
fn map_error(error:BuildError)->io::Error {
    match error {
        BuildError::Cancelled=>cancelled(),
        BuildError::Allocation|BuildError::MemoryLimit=>memory_error(),
        _=>io::Error::new(io::ErrorKind::InvalidInput,format!("{error:?}")),
    }
}
struct Job {
    result:mpsc::Receiver<Result<Vec<u8>,BuildError>>,
    thread:JoinHandle<()>,
}

/// Streaming encoder with ordered, owned worker results. No borrowed
/// buffers or pointers cross thread boundaries. Drop always joins workers.
pub struct Writer<W:Write> {
    inner:Option<W>,
    options:Options,
    workers:usize,
    budget:usize,
    buffer:Vec<u8>,
    jobs:VecDeque<Job>,
    stop:Arc<AtomicBool>,
    failed:bool,
    history:Vec<u8>,
    position_mod4:usize,
}
impl<W:Write> Writer<W> {
    pub fn new(inner:W,options:Options)->io::Result<Self> {
        let (workers,budget)=options.limits()?;
        if options.cancellation.load(Ordering::Acquire) {return Err(cancelled());}
        Ok(Self {inner:Some(inner),options,workers,budget,buffer:Vec::new(),
            jobs:VecDeque::new(),stop:Arc::new(AtomicBool::new(false)),failed:false,history:Vec::new(),position_mod4:0})
    }
    pub fn worker_count(&self)->usize {self.workers}
    fn ready(&mut self)->io::Result<()> {
        if self.failed {return Err(io::Error::new(io::ErrorKind::BrokenPipe,"safe encoder stream failed"));}
        if self.options.cancellation.load(Ordering::Acquire) {
            self.failed=true;self.stop.store(true,Ordering::Release);return Err(cancelled());
        }
        Ok(())
    }
    fn fail<T>(&mut self,error:io::Error)->io::Result<T> {
        self.failed=true;self.stop.store(true,Ordering::Release);Err(error)
    }
    fn drain_one(&mut self)->io::Result<()> {
        self.ready()?;
        let Some(job)=self.jobs.pop_front() else {return Ok(())};
        let result=loop {
            if self.options.cancellation.load(Ordering::Acquire) {
                self.stop.store(true,Ordering::Release);break Err(cancelled());
            }
            match job.result.recv_timeout(Duration::from_millis(10)) {
                Ok(result)=>break result.map_err(map_error),
                Err(mpsc::RecvTimeoutError::Timeout)=>continue,
                Err(mpsc::RecvTimeoutError::Disconnected)=>break Err(io::Error::other("safe encoder worker failed")),
            }
        };
        let joined=job.thread.join();
        let bytes=match result {Ok(bytes)=>bytes,Err(error)=>return self.fail(error)};
        if joined.is_err() {return self.fail(io::Error::other("safe encoder worker panicked"));}
        self.write_block(bytes)
    }
    fn write_block(&mut self, mut bytes: Vec<u8>) -> io::Result<()> {
        self.ready()?;
        // Each worker result is independently terminated. Only finish emits the stream
        // terminator, otherwise decoders would silently stop at the first block.
        if bytes.pop()!=Some(0) {return self.fail(io::Error::other("missing LZMA2 terminator"));}
        if let Err(error)=self.inner.as_mut().unwrap().write_all(&bytes) {return self.fail(error);}
        Ok(())
    }
    fn submit(&mut self, flushing: bool)->io::Result<()> {
        if self.buffer.is_empty() {return Ok(())}
        self.ready()?;
        while self.jobs.len()>=self.workers {self.drain_one()?;}
        let prefix=self.history.len();
        self.position_mod4=(self.position_mod4+self.buffer.len())&3;
        let buffer = std::mem::take(&mut self.buffer);
        let input = if prefix == 0 {
            buffer
        } else {
            let mut input = std::mem::take(&mut self.history);
            if input.try_reserve_exact(buffer.len()).is_err() {return self.fail(memory_error());}
            input.extend_from_slice(&buffer);
            input
        };
        if self.options.overlap>0 {
            let maximum=self.options.overlap.min(input.len());
            let keep=maximum.saturating_sub((maximum.wrapping_sub(self.position_mod4))&3);
            if self.history.try_reserve_exact(keep).is_err() {return self.fail(memory_error());}
            self.history.extend_from_slice(&input[input.len()-keep..]);
        }
        let parameters=self.options.parameters.unwrap_or(Parameters{depth:self.options.depth,fast_length:273,cycles:1,strategy:Strategy::Fast});let budget=self.budget;
        let caller_handles_two_worker_block =
            self.workers == 2 && (self.jobs.len() == 1 || (prefix == 0 && self.options.overlap != 0));
        if self.workers == 1 || caller_handles_two_worker_block || (flushing && self.jobs.is_empty()) {
            let bytes = match encode_segment(&input, prefix, parameters, budget, &self.options.cancellation) {
                Ok(bytes) => bytes,
                Err(error) => return self.fail(map_error(error)),
            };
            // A two-worker stream can encode on the caller while one block
            // runs in the background. Commit the earlier block first.
            self.drain_one()?;
            return self.write_block(bytes);
        }
        let stop=self.stop.clone();
        let (sender,result)=mpsc::sync_channel(1);
        let thread=match thread::Builder::new().name("fl2-safe".into()).stack_size(2<<20).spawn(move|| {
            let encoded=encode_segment(&input,prefix,parameters,budget,&stop);
            let _=sender.send(encoded);
        }) {Ok(thread)=>thread,Err(error)=>return self.fail(error)};
        self.jobs.push_back(Job {result,thread});
        Ok(())
    }
    pub fn finish(mut self)->io::Result<W> {
        self.flush()?;
        if let Err(error)=self.inner.as_mut().unwrap().write_all(&[0]) {return self.fail(error);}
        if let Err(error)=self.inner.as_mut().unwrap().flush() {return self.fail(error);}
        Ok(self.inner.take().unwrap())
    }
}
impl<W:Write> Write for Writer<W> {
    fn write(&mut self,mut bytes:&[u8])->io::Result<usize> {
        self.ready()?;
        let count=bytes.len();
        while !bytes.is_empty() {
            self.ready()?;
            let n=bytes.len().min(self.options.block_size-self.buffer.len());
            let required = self.buffer.len() + n;
            if self.buffer.capacity() < required {
                let capacity = required.next_power_of_two().min(self.options.block_size);
                if self.buffer.try_reserve_exact(capacity - self.buffer.len()).is_err() {
                    return self.fail(memory_error());
                }
            }
            self.buffer.extend_from_slice(&bytes[..n]);bytes=&bytes[n..];
            if self.buffer.len()==self.options.block_size {self.submit(false)?;}
        }
        Ok(count)
    }
    fn flush(&mut self)->io::Result<()> {
        self.ready()?;self.submit(true)?;
        while !self.jobs.is_empty() {self.drain_one()?;}
        if let Err(error)=self.inner.as_mut().unwrap().flush() {return self.fail(error);}
        Ok(())
    }
}
impl<W:Write> Drop for Writer<W> {
    fn drop(&mut self) {
        self.stop.store(true,Ordering::Release);
        for job in self.jobs.drain(..) {let _=job.thread.join();}
    }
}
