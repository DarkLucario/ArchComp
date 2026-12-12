//! LZX decoder, WIM flavour: 32 KiB window, every chunk independent, 1-bit block size
//! flag, E8 translation always on with file size 12000000.
use super::xpress::{build, Huff};
use super::*;

const MAIN_LITERALS: usize = 256;
const NUM_LENGTHS: usize = 249;
const MIN_MATCH: usize = 2;

struct Bits<'a> {
    inp: &'a [u8],
    ip: usize,
    buf: u32,
    n: u32,
}

impl Bits<'_> {
    fn refill(&mut self) {
        let w = if self.ip + 1 < self.inp.len() { u16::from_le_bytes([self.inp[self.ip], self.inp[self.ip + 1]]) as u32 } else { 0 };
        self.ip += 2;
        self.buf |= w << (16 - self.n);
        self.n += 16;
    }
    fn peek(&mut self, k: u32) -> u32 {
        while self.n < k {
            self.refill();
        }
        self.buf >> (32 - k)
    }
    fn skip(&mut self, k: u32) {
        self.buf <<= k;
        self.n -= k;
    }
    fn read(&mut self, k: u32) -> u32 {
        if k == 0 {
            return 0;
        }
        let v = self.peek(k);
        self.skip(k);
        v
    }
    fn sym(&mut self, h: &Huff) -> Res<usize> {
        let v = self.peek(h.bits);
        let (s, l) = h.table[v as usize];
        if l == 0 {
            return Err(bad("LZX: bad code"));
        }
        self.skip(l as u32);
        Ok(s as usize)
    }
}

/// Read code lengths delta-coded with a pretree.
fn read_lens(b: &mut Bits, lens: &mut [u8]) -> Res<()> {
    let mut pre = [0u8; 20];
    for p in pre.iter_mut() {
        *p = b.read(4) as u8;
    }
    let pt = build(&pre, 16)?;
    let mut i = 0;
    while i < lens.len() {
        let s = b.sym(&pt)?;
        match s {
            0..=16 => {
                lens[i] = ((lens[i] as i32 - s as i32 + 17) % 17) as u8;
                i += 1;
            }
            17 => {
                let n = 4 + b.read(4) as usize;
                for _ in 0..n.min(lens.len() - i) {
                    lens[i] = 0;
                    i += 1;
                }
            }
            18 => {
                let n = 20 + b.read(5) as usize;
                for _ in 0..n.min(lens.len() - i) {
                    lens[i] = 0;
                    i += 1;
                }
            }
            _ => {
                let n = 4 + b.read(1) as usize;
                let s2 = b.sym(&pt)?;
                if s2 > 16 {
                    return Err(bad("LZX: bad pretree"));
                }
                for _ in 0..n.min(lens.len() - i) {
                    lens[i] = ((lens[i] as i32 - s2 as i32 + 17) % 17) as u8;
                    i += 1;
                }
            }
        }
    }
    Ok(())
}

fn tables() -> (Vec<u32>, Vec<u32>) {
    let mut extra = vec![];
    for i in 0..50u32 {
        extra.push(if i < 4 { 0 } else { ((i - 2) / 2).min(17) });
    }
    let mut base = vec![0u32; 50];
    for i in 1..50 {
        base[i] = base[i - 1] + (1 << extra[i - 1]);
    }
    (extra, base)
}

/// Decompress one WIM LZX chunk.
pub fn decompress_wim(inp: &[u8], out_len: usize) -> Res<Vec<u8>> {
    let window_bits = 15;
    let num_slots = 2 * window_bits as usize; // 30 for a 32 KiB window
    let main_syms = MAIN_LITERALS + 8 * num_slots;
    let (extra, base) = tables();
    let mut out: Vec<u8> = Vec::with_capacity(out_len);
    let mut b = Bits { inp, ip: 0, buf: 0, n: 0 };
    let mut main_lens = vec![0u8; main_syms];
    let mut len_lens = vec![0u8; NUM_LENGTHS];
    let mut r = [1usize, 1, 1];
    while out.len() < out_len {
        let btype = b.read(3);
        let bsize = if b.read(1) == 1 { 32768 } else { ((b.read(8) << 8) | b.read(8)) as usize };
        let bsize = bsize.min(out_len - out.len());
        match btype {
            1 | 2 => {
                let mut aligned: Option<Huff> = None;
                if btype == 2 {
                    let mut al = [0u8; 8];
                    for a in al.iter_mut() {
                        *a = b.read(3) as u8;
                    }
                    aligned = Some(build(&al, 7)?);
                }
                read_lens(&mut b, &mut main_lens[..MAIN_LITERALS])?;
                read_lens(&mut b, &mut main_lens[MAIN_LITERALS..])?;
                let main = build(&main_lens, 16)?;
                read_lens(&mut b, &mut len_lens)?;
                let lent = if len_lens.iter().any(|&l| l > 0) { Some(build(&len_lens, 16)?) } else { None };
                let end = out.len() + bsize;
                while out.len() < end {
                    let s = b.sym(&main)?;
                    if s < MAIN_LITERALS {
                        out.push(s as u8);
                        continue;
                    }
                    let s = s - MAIN_LITERALS;
                    let mut len = s & 7;
                    let slot = s >> 3;
                    if len == 7 {
                        len += b.sym(lent.as_ref().ok_or_else(|| bad("LZX: no length tree"))?)?;
                    }
                    len += MIN_MATCH;
                    let off = match slot {
                        0 => r[0],
                        1 => {
                            r.swap(0, 1);
                            r[0]
                        }
                        2 => {
                            r.swap(0, 2);
                            r[0]
                        }
                        _ => {
                            let eb = extra[slot];
                            let mut f = base[slot] as usize;
                            if let (Some(al), true) = (&aligned, eb >= 3) {
                                f += (b.read(eb - 3) as usize) << 3;
                                f += b.sym(al)?;
                            } else {
                                f += b.read(eb) as usize;
                            }
                            let o = f - 2;
                            r[2] = r[1];
                            r[1] = r[0];
                            r[0] = o;
                            o
                        }
                    };
                    if off == 0 || off > out.len() {
                        return Err(bad("LZX: bad match offset"));
                    }
                    for _ in 0..len {
                        let v = out[out.len() - off];
                        out.push(v);
                    }
                }
            }
            3 => {
                // align to 16 bits (if already aligned, skip 16 bits), then R0..R2 and raw bytes
                let rem = b.n % 16;
                if rem == 0 {
                    if b.n == 0 {
                        b.ip += 2;
                    } else {
                        b.n -= 16;
                    }
                } else {
                    b.n -= rem;
                }
                b.ip -= (b.n / 8) as usize;
                b.buf = 0;
                b.n = 0;
                let mut ip = b.ip;
                if ip + 12 > inp.len() {
                    return Err(bad("LZX: truncated"));
                }
                for k in 0..3 {
                    r[k] = le32(inp, ip + 4 * k) as usize;
                }
                ip += 12;
                let n = bsize.min(inp.len().saturating_sub(ip));
                out.extend_from_slice(&inp[ip..ip + n]);
                ip += n;
                if n % 2 == 1 {
                    ip += 1;
                }
                b.ip = ip;
            }
            _ => return Err(bad("LZX: bad block type")),
        }
    }
    out.truncate(out_len);
    e8_undo(&mut out);
    Ok(out)
}

fn e8_undo(d: &mut [u8]) {
    const FILE_SIZE: i64 = 12_000_000;
    if d.len() <= 10 {
        return;
    }
    let mut i = 0;
    while i < d.len() - 10 {
        if d[i] == 0xE8 {
            let abs = i32::from_le_bytes(d[i + 1..i + 5].try_into().unwrap()) as i64;
            let pos = i as i64;
            if abs >= -pos && abs < FILE_SIZE {
                let rel = if abs >= 0 { abs - pos } else { abs + FILE_SIZE };
                d[i + 1..i + 5].copy_from_slice(&(rel as i32).to_le_bytes());
            }
            i += 5;
        } else {
            i += 1;
        }
    }
}
