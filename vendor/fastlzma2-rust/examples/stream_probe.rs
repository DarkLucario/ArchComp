//! Development-only interoperability probe for the safe fast-parser stream.
use fastlzma2_rust::stream::{Options,Writer};
use std::{fs::File,io::{self,Read,Write}};
fn main()->io::Result<()> {
    let a:Vec<_>=std::env::args().collect();
    if a.len()!=5 {return Err(io::Error::new(io::ErrorKind::InvalidInput,"input output block_size threads"));}
    let block_size=a[3].parse().map_err(|_|io::Error::other("invalid block size"))?;
    let threads=a[4].parse().map_err(|_|io::Error::other("invalid threads"))?;
    let mut input=File::open(&a[1])?;
    let mut writer=Writer::new(File::create(&a[2])?,Options {block_size,threads,..Options::default()})?;
    let mut buffer=[0;7127];
    loop {let n=input.read(&mut buffer)?;if n==0 {break;}writer.write_all(&buffer[..n])?;}
    writer.finish()?;Ok(())
}
