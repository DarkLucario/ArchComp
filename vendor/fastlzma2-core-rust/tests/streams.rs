use fastlzma2_core_rust::{Options,Writer};
use std::{io::{self,Read,Write},sync::{Arc,atomic::{AtomicBool,Ordering}},time::{Duration,Instant}};
fn data(n:usize)->Vec<u8> {
    let mut seed=43123u32;
    (0..n).map(|i| {
        seed^=seed<<13;seed^=seed>>17;seed^=seed<<5;
        if i%8192<4096 {(i%17) as u8}else{seed as u8}
    }).collect()
}
fn options(level:u32,threads:u32)->Options {
    let mut o=Options::new(level,threads);o.dictionary_override=Some(1<<20);o
}
fn decode(bytes:&[u8],dict:u32)->Vec<u8> {
    let mut out=Vec::new();
    lzma_rust2::Lzma2Reader::new(bytes,dict,None).read_to_end(&mut out).unwrap();out
}
#[test]
fn all_levels_and_thread_counts_roundtrip() {
    let input=data(80000);
    for level in 1..=10 {for threads in [1,2,4,6,8,16] {
        let mut writer=Writer::new(Vec::new(),options(level,threads)).unwrap();
        writer.write_all(&input).unwrap();
        let out=writer.finish().unwrap();
        assert_eq!(decode(&out,1<<20),input,"level {level}, threads {threads}");
    }}
}

#[test]
fn large_fast_and_optimal_streams_match_across_worker_counts() {
    let input = data((1 << 20) + 12345);
    for level in [1, 3] {
        let encode = |threads| {
            let mut writer = Writer::new(Vec::new(), options(level, threads)).unwrap();
            for part in input.chunks(32771) {
                writer.write_all(part).unwrap();
            }
            writer.finish().unwrap()
        };
        let single_worker = encode(1);
        assert_eq!(decode(&single_worker, 1 << 20), input);
        assert_eq!(single_worker, encode(2));
        assert_eq!(single_worker, encode(4));
    }
}
#[test]
fn empty_small_and_dictionary_boundaries() {
    for n in [0,1,2,3,65535,65536,65537,(1<<20)-1,1<<20,(1<<20)+1,2400000] {
        let input=data(n);
        let mut writer=Writer::new(Vec::new(),options(6,4)).unwrap();
        for part in input.chunks(7127) {writer.write_all(part).unwrap();}
        let out=writer.finish().unwrap();
        assert_eq!(decode(&out,1<<20),input,"size {n}");
    }
}
#[test]
fn compressed_chunk_limits_and_small_dictionaries() {
    // A compressible stream must cross the 2 MiB uncompressed LZMA2 chunk
    // limit even when its compressed output is much smaller than 64 KiB.
    let input=vec![42; (2<<20)+1024];
    for level in [1,5,10] {
        let mut o=Options::new(level,2);o.dictionary_override=Some(4<<20);
        let mut writer=Writer::new(Vec::new(),o).unwrap();
        writer.write_all(&input).unwrap();
        assert_eq!(decode(&writer.finish().unwrap(),4<<20),input);
        for dictionary in [4096,5000,8192,12345] {
            let data=data(32769);
            let mut o=options(level,4);o.dictionary_override=Some(dictionary);
            let mut writer=Writer::new(Vec::new(),o).unwrap();
            writer.write_all(&data[..3]).unwrap();writer.flush().unwrap();
            writer.write_all(&data[3..]).unwrap();
            assert_eq!(decode(&writer.finish().unwrap(),dictionary),data);
        }
    }
}
#[test]
fn flush_keeps_stream_writable() {
    let input=data(300000);
    let mut writer=Writer::new(Vec::new(),options(6,2)).unwrap();
    writer.write_all(&input[..90000]).unwrap();writer.flush().unwrap();
    writer.write_all(&input[90000..]).unwrap();
    assert_eq!(decode(&writer.finish().unwrap(),1<<20),input);
}
#[test]
fn low_memory_and_invalid_options_are_rejected() {
    let mut o=options(6,2);o.memory_limit=8<<20;
    assert!(Writer::new(Vec::new(),o).is_err());
    assert!(Writer::new(Vec::new(),Options::new(0,1)).is_err());
    assert!(Writer::new(Vec::new(),Options::new(11,1)).is_err());
    assert!(Writer::new(Vec::new(),Options::new(1,17)).is_err());
}
struct Broken;
impl Write for Broken {
    fn write(&mut self,_:&[u8])->io::Result<usize>{Err(io::Error::other("test disk full"))}
    fn flush(&mut self)->io::Result<()>{Ok(())}
}
#[test]
fn output_failure_is_preserved() {
    let mut writer=Writer::new(Broken,options(1,1)).unwrap();
    writer.write_all(b"archive payload").unwrap();
    assert_eq!(writer.finish().err().unwrap().to_string(),"test disk full");
}
#[test]
fn cancellation_during_compression_joins_workers() {
    let flag=Arc::new(AtomicBool::new(false));
    let flag2=flag.clone();
    let mut o=Options::new(10,4);o.dictionary_override=Some(8<<20);o.cancellation=flag.clone();
    let input=data(12<<20);
    let mut writer=Writer::new(Vec::new(),o).unwrap();
    let cancel=std::thread::spawn(move|| {std::thread::sleep(Duration::from_millis(30));flag2.store(true,Ordering::Release);});
    let began=Instant::now();
    let result=writer.write_all(&input).and_then(|_|writer.finish().map(|_|()));
    cancel.join().unwrap();
    assert_eq!(result.unwrap_err().to_string(),"cancelled");
    assert!(began.elapsed()<Duration::from_secs(10));
}
