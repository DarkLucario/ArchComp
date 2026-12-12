//! XPRESS Huffman ([MS-XCA] "LZ77+Huffman"), as used in WIM chunks.
use super::*;

/// Canonical Huffman table: index by the next `bits` bits (MSB first) -> (symbol, length).
pub(crate) struct Huff {
    pub table: Vec<(u16, u8)>,
    pub bits: u32,
}

pub(crate) fn build(lens: &[u8], bits: u32) -> Res<Huff> {
    let mut table = vec![(0u16, 0u8); 1 << bits];
    let mut code: u32 = 0;
    let mut any = false;
    for len in 1..=bits {
        for (sym, &l) in lens.iter().enumerate() {
            if l as u32 != len {
                continue;
            }
            any = true;
            let span = 1u32 << (bits - len);
            let start = code << (bits - len);
            if (start + span) as usize > table.len() {
                return Err(bad("bad Huffman table"));
            }
            for k in start..start + span {
                table[k as usize] = (sym as u16, len as u8);
            }
            code += 1;
        }
        code <<= 1;
    }
    if !any {
        return Err(bad("empty Huffman table"));
    }
    Ok(Huff { table, bits })
}

pub fn decompress(inp: &[u8], out_len: usize) -> Res<Vec<u8>> {
    let mut out: Vec<u8> = Vec::with_capacity(out_len);
    let mut ip = 0usize;
    let rd16 = |ip: &mut usize| -> u32 {
        let v = if *ip + 1 < inp.len() { u16::from_le_bytes([inp[*ip], inp[*ip + 1]]) as u32 } else { 0 };
        *ip += 2;
        v
    };
    while out.len() < out_len {
        if ip + 256 > inp.len() {
            return Err(bad("XPRESS: truncated"));
        }
        let mut lens = [0u8; 512];
        for i in 0..256 {
            lens[2 * i] = inp[ip + i] & 15;
            lens[2 * i + 1] = inp[ip + i] >> 4;
        }
        ip += 256;
        let h = build(&lens, 15)?;
        let mut next: u32 = (rd16(&mut ip) << 16) | rd16(&mut ip);
        let mut extra: i32 = 16;
        let block_end = (out.len() + 65536).min(out_len);
        while out.len() < block_end {
            let (sym, l) = h.table[(next >> 17) as usize];
            if l == 0 {
                return Err(bad("XPRESS: bad code"));
            }
            next <<= l;
            extra -= l as i32;
            if extra < 0 {
                next |= rd16(&mut ip) << (-extra);
                extra += 16;
            }
            if sym < 256 {
                out.push(sym as u8);
                continue;
            }
            let s = sym - 256;
            let mut len = (s & 15) as usize;
            let obits = (s >> 4) as u32;
            if len == 15 {
                let b = *inp.get(ip).ok_or_else(|| bad("XPRESS: truncated"))? as usize;
                ip += 1;
                len = if b == 255 {
                    let v = rd16(&mut ip) as usize;
                    if v < 15 {
                        return Err(bad("XPRESS: bad length"));
                    }
                    v
                } else {
                    b + 15
                };
            }
            len += 3;
            let mut off = 1usize << obits;
            if obits > 0 {
                off += (next >> (32 - obits)) as usize;
                next = if obits == 32 { 0 } else { next << obits };
                extra -= obits as i32;
                if extra < 0 {
                    next |= rd16(&mut ip) << (-extra);
                    extra += 16;
                }
            }
            if off > out.len() {
                return Err(bad("XPRESS: bad offset"));
            }
            for _ in 0..len {
                if out.len() >= out_len {
                    break;
                }
                let v = out[out.len() - off];
                out.push(v);
            }
        }
    }
    Ok(out)
}
