//! CD sector parity. CHD drops parity that the reader can recompute exactly.

use super::cd::SECTOR;

const SYNC: [u8; 12] = [0, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 0];
const ADDRESS: usize = 12;
const MODE: usize = 15;
const PARITY: usize = 0x81c;

struct Code {
    majors: usize,
    minors: usize,
    multiplier: usize,
    step: usize,
    start: usize,
}

const P: Code = Code { majors: 86, minors: 24, multiplier: 2, step: 86, start: PARITY };
const Q: Code = Code { majors: 52, minors: 43, multiplier: 86, step: 88, start: 0x8c8 };

/// Doubling in GF(256), and the inverse of `x ^ 2x`.
const TABLES: ([u8; 256], [u8; 256]) = {
    let (mut forward, mut back) = ([0; 256], [0; 256]);
    let mut i = 0;
    while i < 256 {
        let doubled = (i << 1) ^ if i & 0x80 != 0 { 0x11d } else { 0 };
        forward[i] = doubled as u8;
        back[i ^ (doubled & 0xff)] = i as u8;
        i += 1;
    }
    (forward, back)
};

impl Code {
    fn matches(&self, sector: &[u8]) -> bool {
        let (forward, back) = &TABLES;
        // Mode 2 parity treats the sector address as zero.
        let skipped = if sector[MODE] == 2 { 4 } else { 0 };
        (0..self.majors).all(|major| {
            let mut index = (major >> 1) * self.multiplier + (major & 1);
            let (mut a, mut b) = (0u8, 0u8);
            for _ in 0..self.minors {
                let value = if index < skipped { 0 } else { sector[ADDRESS + index] };
                a = forward[usize::from(a ^ value)];
                b ^= value;
                index = (index + self.step) % (self.majors * self.minors);
            }
            a = back[usize::from(forward[usize::from(a)] ^ b)];
            sector[self.start + major] == a && sector[self.start + self.majors + major] == a ^ b
        })
    }
}

/// Zeroes the sync header and parity if a reader would restore the same bytes.
pub(super) fn strip(sector: &mut [u8]) -> bool {
    debug_assert_eq!(sector.len(), SECTOR);
    let restorable = sector.starts_with(&SYNC) && P.matches(sector) && Q.matches(sector);
    if restorable {
        sector[..SYNC.len()].fill(0);
        sector[PARITY..].fill(0);
    }
    restorable
}
