use fastlzma2_rust::stream::{Options,Writer};
use std::{io::{self,Read,Write},sync::{Arc,atomic::{AtomicBool,Ordering}},time::{Duration,Instant}};
fn data(n:usize)->Vec<u8> {
    let mut seed=43123u32;
    (0..n).map(|i| {seed^=seed<<13;seed^=seed>>17;seed^=seed<<5;
        if i%8192<4096 {(i%17) as u8}else{seed as u8}}).collect()
}
fn opts(threads:usize)->Options {Options {threads,block_size:16384,..Options::default()}}
fn decode(bytes:&[u8],dictionary:u32)->Vec<u8> {
    let mut result=vec![];
    lzma_rust2::Lzma2Reader::new(bytes,dictionary,None).read_to_end(&mut result).unwrap();result
}
#[test]
fn parallel_output_is_ordered_and_deterministic() {
    let input=data(140000);let mut expected=None;
    for threads in [1,2,4,6,8,16] {
        let mut w=Writer::new(vec![],opts(threads)).unwrap();
        for part in input.chunks(7127) {w.write_all(part).unwrap();}
        let output=w.finish().unwrap();
        assert_eq!(decode(&output,16384),input);
        if let Some(ref expected)=expected {assert_eq!(&output,expected);} else {expected=Some(output);}
    }
}
#[test]
fn empty_boundaries_flush_and_continue() {
    for size in [0,1,2,16383,16384,16385,65536,65537] {
        let input=data(size);let mut w=Writer::new(vec![],opts(4)).unwrap();
        w.write_all(&input[..size/2]).unwrap();w.flush().unwrap();w.flush().unwrap();
        w.write_all(&input[size/2..]).unwrap();
        assert_eq!(decode(&w.finish().unwrap(),16384),input);
    }
}
struct Broken;
impl Write for Broken {
    fn write(&mut self,_:&[u8])->io::Result<usize>{Err(io::Error::other("disk full"))}
    fn flush(&mut self)->io::Result<()>{Ok(())}
}
#[test]
fn output_failure_poisoning() {
    let mut w=Writer::new(Broken,opts(4)).unwrap();w.write_all(b"abc").unwrap();
    assert_eq!(w.flush().unwrap_err().to_string(),"disk full");
    assert_eq!(w.write(b"more").unwrap_err().kind(),io::ErrorKind::BrokenPipe);
}
#[test]
fn memory_and_parameters_are_checked_before_work() {
    let mut invalid=fastlzma2_rust::encoder::Parameters::level(5).unwrap();
    invalid.fast_length=274;
    for o in [Options {threads:17,..opts(1)},Options {depth:3,..opts(1)},
        Options {parameters:Some(invalid),..opts(1)},
        Options {block_size:4095,..opts(1)},Options {memory_limit:1024,..opts(1)}] {
        assert!(Writer::new(vec![],o).is_err());
    }
    let w=Writer::new(vec![],Options {memory_limit:12<<20,..opts(16)}).unwrap();
    assert_eq!(w.worker_count(),1);
}
#[test]
fn cancellation_and_drop_join_workers_without_cancelling_shared_flag() {
    let flag=Arc::new(AtomicBool::new(false));
    let mut w=Writer::new(vec![],Options {block_size:1<<20,depth:254,cancellation:flag.clone(),..opts(4)}).unwrap();
    w.write_all(&vec![b'a';2<<20]).unwrap();
    let now=Instant::now();flag.store(true,Ordering::Release);
    assert_eq!(w.flush().unwrap_err().to_string(),"cancelled");drop(w);
    assert!(now.elapsed()<Duration::from_secs(5));
    flag.store(false,Ordering::Release);
    let mut w=Writer::new(vec![],Options {cancellation:flag.clone(),..opts(4)}).unwrap();
    w.write_all(&data(32768)).unwrap();drop(w);
    assert!(!flag.load(Ordering::Acquire));
}

#[test]
fn short_writes_and_interrupted_output_are_handled() {
    struct Short {data:Vec<u8>,interrupt:bool}
    impl Write for Short {
        fn write(&mut self,bytes:&[u8])->io::Result<usize> {
            self.interrupt=!self.interrupt;
            if self.interrupt {return Err(io::ErrorKind::Interrupted.into());}
            let n=bytes.len().min(7);self.data.extend_from_slice(&bytes[..n]);Ok(n)
        }
        fn flush(&mut self)->io::Result<()> {Ok(())}
    }
    let input=data(70000);
    let mut w=Writer::new(Short{data:vec![],interrupt:false},opts(4)).unwrap();
    w.write_all(&input).unwrap();
    assert_eq!(decode(&w.finish().unwrap().data,16384),input);
}

#[test]
fn randomized_write_and_flush_boundaries() {
    let input=data(80000);
    for seed in 1..=32u32 {
        let mut rng=seed;let mut offset=0;
        let mut w=Writer::new(vec![],opts(1+seed as usize%4)).unwrap();
        while offset<input.len() {
            rng=rng.wrapping_mul(1664525).wrapping_add(1013904223);
            let n=(1+rng as usize%10001).min(input.len()-offset);
            w.write_all(&input[offset..offset+n]).unwrap();offset+=n;
            if rng%5==0 {w.flush().unwrap();}
        }
        assert_eq!(decode(&w.finish().unwrap(),16384),input,"seed {seed}");
    }
}

#[test]
fn all_strategies_with_history_and_unaligned_flushes() {
    use fastlzma2_rust::encoder::Parameters;
    let mut input=data(50000);input.extend_from_within(40000..50000);
    for level in 1..=10 {
        for threads in [1,4] {
            let mut options=opts(threads);options.parameters=Parameters::level(level);options.overlap=4096;
            let mut w=Writer::new(vec![],options).unwrap();
            w.write_all(&input[..1]).unwrap();w.flush().unwrap();
            w.write_all(&input[1..17]).unwrap();w.flush().unwrap();
            w.write_all(&input[17..301]).unwrap();w.flush().unwrap();
            w.write_all(&input[301..]).unwrap();
            let result=w.finish().unwrap();
            assert_eq!(decode(&result,32768),input,"level {level}, workers {threads}");
        }
    }
}
