//! Unix `compress` (.Z) LZW decoder.
use super::*;

pub struct ZReader<R> {
    inner: R,
    maxbits: u32,
    block: bool,
    // bit input
    buf: Vec<u8>,
    base: u64, // absolute bit position of buf[0]
    pos: u64,  // absolute bit position of the next code
    group: u64, // where codes of the current width started
    eof: bool,
    // dictionary
    prefix: Vec<u16>,
    suffix: Vec<u8>,
    n_bits: u32,
    maxcode: u32,
    free: u32,
    old: Option<u32>,
    first: u8,
    out: Vec<u8>,
    out_pos: usize,
    done: bool,
}

impl<R: Read> ZReader<R> {
    pub fn new(mut inner: R) -> Res<Self> {
        let mut h = [0u8; 3];
        if read_full(&mut inner, &mut h)? != 3 || h[0] != 0x1F || h[1] != 0x9D {
            return Err(bad("not a .Z file"));
        }
        let maxbits = (h[2] & 0x1F) as u32;
        if !(9..=16).contains(&maxbits) {
            return Err(bad("unsupported .Z code size"));
        }
        let block = h[2] & 0x80 != 0;
        let mut prefix = vec![0u16; 1 << 16];
        let mut suffix = vec![0u8; 1 << 16];
        for i in 0..256 {
            suffix[i] = i as u8;
            prefix[i] = 0;
        }
        Ok(ZReader {
            inner,
            maxbits,
            block,
            buf: vec![],
            base: 0,
            pos: 0,
            group: 0,
            eof: false,
            prefix,
            suffix,
            n_bits: 9,
            maxcode: (1 << 9) - 1,
            free: if block { 257 } else { 256 },
            old: None,
            first: 0,
            out: vec![],
            out_pos: 0,
            done: false,
        })
    }

    /// Next code of n_bits, or None at end of input.
    fn code(&mut self) -> io::Result<Option<u32>> {
        let need_end = self.pos + self.n_bits as u64;
        while self.base + (self.buf.len() as u64) * 8 < need_end && !self.eof {
            // drop consumed bytes
            let drop = ((self.pos - self.base) / 8) as usize;
            if drop > 4096 {
                self.buf.drain(..drop);
                self.base += drop as u64 * 8;
            }
            let mut chunk = [0u8; 8192];
            let n = self.inner.read(&mut chunk)?;
            if n == 0 {
                self.eof = true;
            }
            self.buf.extend_from_slice(&chunk[..n]);
        }
        if self.base + (self.buf.len() as u64) * 8 < need_end {
            return Ok(None);
        }
        let mut v: u32 = 0;
        for k in 0..self.n_bits as u64 {
            let bit = self.pos + k - self.base;
            let byte = self.buf[(bit / 8) as usize];
            if byte >> (bit % 8) & 1 != 0 {
                v |= 1 << k;
            }
        }
        self.pos = need_end;
        Ok(Some(v))
    }

    /// compress(1) reads codes in groups of 8; changing the code size skips the rest of the group.
    fn align_group(&mut self) {
        let g = self.n_bits as u64 * 8;
        let used = (self.pos - self.group) % g;
        if used != 0 {
            self.pos += g - used;
        }
        self.group = self.pos;
    }

    fn step(&mut self) -> io::Result<()> {
        if self.free > self.maxcode && self.n_bits < self.maxbits {
            self.align_group();
            self.n_bits += 1;
            self.maxcode = if self.n_bits == self.maxbits { 1 << self.maxbits } else { (1 << self.n_bits) - 1 };
        }
        let Some(code) = self.code()? else {
            self.done = true;
            return Ok(());
        };
        if code == 256 && self.block {
            self.align_group();
            self.n_bits = 9;
            self.maxcode = (1 << 9) - 1;
            self.free = 256;
            return Ok(());
        }
        let Some(old) = self.old else {
            if code > 255 {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "corrupt .Z data"));
            }
            self.first = code as u8;
            self.out.push(code as u8);
            self.old = Some(code);
            return Ok(());
        };
        let mut stack = vec![];
        let mut c = code;
        if c >= self.free {
            if c > self.free {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "corrupt .Z data"));
            }
            stack.push(self.first);
            c = old;
        }
        while c >= 256 {
            stack.push(self.suffix[c as usize]);
            c = self.prefix[c as usize] as u32;
        }
        self.first = self.suffix[c as usize];
        stack.push(self.first);
        stack.reverse();
        self.out.extend_from_slice(&stack);
        if self.free < (1 << self.maxbits) {
            self.prefix[self.free as usize] = old as u16;
            self.suffix[self.free as usize] = self.first;
            self.free += 1;
        }
        self.old = Some(code);
        Ok(())
    }
}

impl<R: Read> Read for ZReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while self.out_pos >= self.out.len() {
            if self.done {
                return Ok(0);
            }
            self.out.clear();
            self.out_pos = 0;
            for _ in 0..64 {
                self.step()?;
                if self.done {
                    break;
                }
            }
        }
        let n = buf.len().min(self.out.len() - self.out_pos);
        buf[..n].copy_from_slice(&self.out[self.out_pos..self.out_pos + n]);
        self.out_pos += n;
        Ok(n)
    }
}
