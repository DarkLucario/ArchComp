//! Apple Data Compression (ADC), used in old DMG images.
use super::*;

pub fn decompress(inp: &[u8], out_len: usize) -> Res<Vec<u8>> {
    let mut out: Vec<u8> = Vec::with_capacity(out_len);
    let mut i = 0;
    while i < inp.len() && out.len() < out_len {
        let c = inp[i];
        if c & 0x80 != 0 {
            let n = (c & 0x7F) as usize + 1;
            let end = (i + 1 + n).min(inp.len());
            out.extend_from_slice(&inp[i + 1..end]);
            i += 1 + n;
        } else {
            let (len, off, step) = if c & 0x40 != 0 {
                if i + 2 >= inp.len() {
                    break;
                }
                ((c & 0x3F) as usize + 4, ((inp[i + 1] as usize) << 8 | inp[i + 2] as usize) + 1, 3)
            } else {
                if i + 1 >= inp.len() {
                    break;
                }
                (((c >> 2) & 0x0F) as usize + 3, (((c & 3) as usize) << 8 | inp[i + 1] as usize) + 1, 2)
            };
            if off > out.len() {
                return Err(bad("ADC: bad offset"));
            }
            for _ in 0..len {
                let v = out[out.len() - off];
                out.push(v);
            }
            i += step;
        }
    }
    out.resize(out_len, 0);
    Ok(out)
}
