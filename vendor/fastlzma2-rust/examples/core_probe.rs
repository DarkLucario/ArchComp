use fastlzma2_rust::{radix, range::{RangeEncoder, PROB_INIT}};
use std::{io::{self, Write}, sync::atomic::AtomicBool};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().collect();
    let data = std::fs::read(&args[2])?;
    let output = if args[1] == "encode" {
        fastlzma2_rust::encoder::encode_block(&data,args[3].parse()?,512<<20,&AtomicBool::new(false))
            .map_err(|e|format!("{e:?}"))?
    } else if args[1] == "radix" {
        let depth = args[3].parse()?;
        let matches = radix::build(&data, depth, 512<<20, &AtomicBool::new(false))
            .map_err(|e|format!("{e:?}"))?;
        let mut out = Vec::new();
        for m in matches {
            out.extend_from_slice(&m.distance.to_le_bytes());
            out.extend_from_slice(&(m.length as u32).to_le_bytes());
        }
        out
    } else {
        let mut rc = RangeEncoder::new();
        let mut probs = [PROB_INIT;256];
        for (i, &byte) in data.iter().enumerate() {
            rc.bit(&mut probs[(i%127)+1], byte&1 != 0);
            rc.tree(&mut probs,8,byte as u32);
            rc.reverse_tree(&mut probs,8,byte as u32);
            rc.direct(byte as u32,8);
        }
        rc.finish()
    };
    io::stdout().lock().write_all(&output)?;
    Ok(())
}
