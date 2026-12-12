use fastlzma2_core_rust::{Options,Writer};
use std::io::{self,Write};
fn main()->Result<(),Box<dyn std::error::Error>> {
    let a:Vec<_>=std::env::args().collect();
    let input=std::fs::read(&a[1])?;
    let mut o=Options::new(a[2].parse()?,a[3].parse()?);
    if let Some(n)=a.get(4) {o.dictionary_override=Some(n.parse()?);}
    let mut writer=Writer::new(io::stdout().lock(),o)?;
    for part in input.chunks(32771) {writer.write_all(part)?;}
    let _=writer.finish()?;Ok(())
}
