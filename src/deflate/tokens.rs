//! Deflate symbols, their statistics, and the costs that the parser gives them.

use super::huffman::{Tables, DISTANCES, LITERALS};

pub(super) const MINIMUM_MATCH: usize = 3;
pub(super) const MAXIMUM_MATCH: usize = 258;
pub(super) const END_OF_BLOCK: usize = 256;
/// Fractional units of one bit in the parser's costs.
const BIT: f32 = 128.0;

/// A literal has length zero and its byte in `value`. A match has its distance there.
#[derive(Clone, Copy, Default)]
pub(super) struct Token {
    pub(super) length: u16,
    pub(super) value: u16,
}

pub(super) fn length_symbol(length: usize) -> (usize, u8, u32) {
    if length == MAXIMUM_MATCH {
        return (285, 0, 0);
    }
    let offset = length - MINIMUM_MATCH;
    if offset < 8 {
        return (257 + offset, 0, 0);
    }
    let extra = offset.ilog2() - 2;
    let symbol = 257 + 4 * extra as usize + (offset >> extra);
    (symbol, extra as u8, (offset & ((1 << extra) - 1)) as u32)
}

pub(super) fn distance_symbol(distance: usize) -> (usize, u8, u32) {
    let offset = distance - 1;
    if offset < 4 {
        return (offset, 0, 0);
    }
    let extra = offset.ilog2() - 1;
    let symbol = 2 * extra as usize + (offset >> extra);
    (symbol, extra as u8, (offset & ((1 << extra) - 1)) as u32)
}

#[derive(Clone)]
pub(super) struct Counts {
    pub(super) literals: [u32; LITERALS],
    pub(super) distances: [u32; DISTANCES],
}

impl Counts {
    pub(super) const EMPTY: Self = Self { literals: [0; LITERALS], distances: [0; DISTANCES] };

    pub(super) fn of(tokens: &[Token]) -> Self {
        let mut counts = Self::EMPTY;
        tokens.iter().for_each(|&token| counts.add(token));
        counts
    }

    pub(super) fn add(&mut self, token: Token) {
        if token.length == 0 {
            self.literals[usize::from(token.value)] += 1;
        } else {
            self.literals[length_symbol(usize::from(token.length)).0] += 1;
            self.distances[distance_symbol(usize::from(token.value)).0] += 1;
        }
    }

    pub(super) fn combine(&self, other: &Self, operation: impl Fn(u32, u32) -> u32) -> Self {
        let mut result = self.clone();
        for (a, b) in result.literals.iter_mut().zip(&other.literals) {
            *a = operation(*a, *b);
        }
        for (a, b) in result.distances.iter_mut().zip(&other.distances) {
            *a = operation(*a, *b);
        }
        result
    }

    /// Size of the length and distance bits that follow the Huffman codes.
    pub(super) fn extra_bits(&self) -> u64 {
        let lengths = self.literals[265..285].iter().enumerate();
        let lengths = lengths.map(|(i, &count)| u64::from(count) * (i as u64 / 4 + 1));
        let distances = self.distances[4..].iter().enumerate();
        let distances = distances.map(|(i, &count)| u64::from(count) * (i as u64 / 2 + 1));
        lengths.sum::<u64>() + distances.sum::<u64>()
    }

    pub(super) fn tables(&self) -> (Tables, u64) {
        let mut literals = self.literals;
        literals[END_OF_BLOCK] = 1;
        let tables = Tables::new(&literals, &self.distances);
        let bits = 3 + tables.bits + self.extra_bits();
        (tables, bits)
    }

    pub(super) fn fixed_bits(&self) -> u64 {
        let literals = self.literals.iter().enumerate();
        let literals =
            literals.map(|(symbol, &n)| u64::from(n) * u64::from(fixed_literal_length(symbol)));
        let distances: u64 = self.distances.iter().map(|&n| 5 * u64::from(n)).sum();
        3 + 7 + literals.sum::<u64>() + distances + self.extra_bits()
    }
}

pub(super) fn fixed_literal_length(symbol: usize) -> u8 {
    match symbol {
        0..=143 => 8,
        144..=255 => 9,
        256..=279 => 7,
        _ => 8,
    }
}

pub(super) struct Costs {
    pub(super) literals: [u32; 256],
    pub(super) lengths: [u32; MAXIMUM_MATCH + 1],
    pub(super) distances: [u32; DISTANCES],
}

impl Costs {
    /// Builds costs from symbol lengths in bits.
    pub(super) fn new(literal: impl Fn(usize) -> f32, distance: impl Fn(usize) -> f32) -> Self {
        let units = |bits: f32| (bits * BIT) as u32;
        let mut costs = Self {
            literals: std::array::from_fn(|symbol| units(literal(symbol))),
            lengths: [0; MAXIMUM_MATCH + 1],
            distances: std::array::from_fn(|symbol| {
                units(distance(symbol) + (symbol / 2).saturating_sub(1) as f32)
            }),
        };
        for (length, cost) in costs.lengths.iter_mut().enumerate().skip(MINIMUM_MATCH) {
            let (symbol, extra, _) = length_symbol(length);
            *cost = units(literal(symbol) + f32::from(extra));
        }
        costs
    }

    pub(super) fn entropy(literals: &[f32; LITERALS], distances: &[f32; DISTANCES]) -> Self {
        let bits = |counts: &[f32]| {
            let total = counts.iter().sum::<f32>().max(1.0).log2();
            counts
                .iter()
                .map(|&n| if n > 0.0 { total - n.log2() } else { total })
                .collect::<Vec<_>>()
        };
        let (literals, distances) = (bits(literals), bits(distances));
        Self::new(|symbol| literals[symbol], |symbol| distances[symbol])
    }

    pub(super) fn fixed() -> Self {
        Self::new(|symbol| f32::from(fixed_literal_length(symbol)), |_| 5.0)
    }
}
