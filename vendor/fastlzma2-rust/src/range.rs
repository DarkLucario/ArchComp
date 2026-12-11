// Bitwise range encoder by Igor Pavlov; modified by Conor McCarthy.
// Original range_enc.c/range_enc.h are public domain.
// Safe Rust port of upstream 967306d39daacf9a14ad923c86fa7f9c4552b59b.

pub const PROB_INIT: u16 = 1024;

/// FastLZMA2's carry-propagating range encoder. Consuming `finish` prevents
/// accidental writes after the five final shift-low operations.
pub struct RangeEncoder {
    low: u64,
    range: u32,
    cache_size: usize,
    cache: u8,
    output: Vec<u8>,
}

impl Default for RangeEncoder {
    fn default() -> Self { Self::new() }
}

impl RangeEncoder {
    pub fn new() -> Self {
        Self { low: 0, range: u32::MAX, cache_size: 0, cache: 0, output: Vec::new() }
    }
    pub fn output_len(&self) -> usize { self.output.len() }
    fn shift_low(&mut self) {
        let low = self.low as u32;
        let high = (self.low >> 32) as u8;
        self.low = low.wrapping_shl(8) as u64;
        if low < 0xff000000 || high != 0 {
            self.output.push(self.cache.wrapping_add(high));
            self.cache = (low >> 24) as u8;
            if self.cache_size != 0 {
                self.output.resize(self.output.len() + self.cache_size, high.wrapping_add(0xff));
                self.cache_size = 0;
            }
        } else {
            self.cache_size += 1;
        }
    }
    #[inline]
    pub fn bit(&mut self, probability: &mut u16, one: bool) {
        let prob = *probability as u32;
        assert!(prob > 0 && prob < 2048, "probability out of range");
        let bound = (self.range >> 11) * prob;
        if one {
            self.low += bound as u64;
            self.range -= bound;
            *probability -= (prob >> 5) as u16;
        } else {
            self.range = bound;
            *probability += ((2048-prob)>>5) as u16;
        }
        if self.range < 1<<24 {
            self.range <<= 8;
            self.shift_low();
        }
    }
    #[inline]
    pub fn tree(&mut self, probabilities: &mut [u16], bits: u32, symbol: u32) {
        assert!((1..=16).contains(&bits));
        assert!(probabilities.len() >= 1usize<<bits && symbol < 1<<bits);
        let mut index = 1;
        for shift in (0..bits).rev() {
            let bit = (symbol>>shift)&1;
            self.bit(&mut probabilities[index],bit!=0);
            index = (index<<1)|bit as usize;
        }
    }
    pub fn reverse_tree(&mut self, probabilities: &mut [u16], bits: u32, symbol: u32) {
        assert!((1..=16).contains(&bits));
        assert!(probabilities.len() >= 1usize<<bits && symbol < 1<<bits);
        let mut index = 1;
        for shift in 0..bits {
            let bit = (symbol>>shift)&1;
            self.bit(&mut probabilities[index],bit!=0);
            index = (index<<1)|bit as usize;
        }
    }
    pub fn direct(&mut self, value: u32, bits: u32) {
        assert!((1..=32).contains(&bits));
        for shift in (0..bits).rev() {
            self.range >>= 1;
            if (value>>shift)&1 != 0 { self.low += self.range as u64; }
            if self.range < 1<<24 {
                self.range <<= 8;
                self.shift_low();
            }
        }
    }
    pub fn finish(mut self) -> Vec<u8> {
        for _ in 0..5 { self.shift_low(); }
        self.output
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn empty_stream_is_five_zero_bytes() {
        assert_eq!(RangeEncoder::new().finish(), [0;5]);
    }
    #[test]
    fn direct_bits_keep_bit_order() {
        let mut encoder = RangeEncoder::new();
        encoder.direct(0x12345678,32);
        let mut split = RangeEncoder::new();
        split.direct(0x1234,16); split.direct(0x5678,16);
        assert_eq!(encoder.finish(),split.finish());
    }
}
