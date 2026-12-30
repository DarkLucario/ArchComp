//! Length-limited Huffman codes and the Deflate dynamic block header.

use super::bits::BitWriter;

pub(super) const LITERALS: usize = 286;
pub(super) const DISTANCES: usize = 30;
const CODE_LENGTH_ORDER: [usize; 19] =
    [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

/// Computes optimal code lengths of at most `limit` bits.
pub(super) fn code_lengths(counts: &[u32], limit: usize, lengths: &mut [u8]) {
    lengths.fill(0);
    let mut leaves: Vec<(u32, usize)> = counts
        .iter()
        .enumerate()
        .filter(|(_, &count)| count > 0)
        .map(|(symbol, &count)| (count, symbol))
        .collect();
    if leaves.len() < 2 {
        for (_, symbol) in leaves {
            lengths[symbol] = 1;
        }
        return;
    }
    leaves.sort_unstable();
    // Package-merge: each level holds the leaves merged with pairs from the level before it.
    let mut levels: Vec<Vec<bool>> = Vec::with_capacity(limit);
    let mut weights: Vec<u64> = Vec::new();
    for _ in 0..limit {
        let mut merged = Vec::with_capacity(leaves.len() + weights.len() / 2);
        let mut is_leaf = Vec::with_capacity(merged.capacity());
        let mut packages = weights.as_chunks::<2>().0.iter().map(|[a, b]| a + b).peekable();
        let mut remaining = leaves.iter().map(|&(count, _)| u64::from(count)).peekable();
        loop {
            let leaf = match (remaining.peek(), packages.peek()) {
                (Some(leaf), Some(package)) => leaf <= package,
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (None, None) => break,
            };
            merged.push(if leaf { remaining.next() } else { packages.next() }.unwrap());
            is_leaf.push(leaf);
        }
        weights = merged;
        levels.push(is_leaf);
    }
    let mut take = 2 * leaves.len() - 2;
    for level in levels.iter().rev() {
        let used = level[..take].iter().filter(|&&leaf| leaf).count();
        for &(_, symbol) in &leaves[..used] {
            lengths[symbol] += 1;
        }
        take = 2 * (take - used);
    }
}

/// Assigns canonical codes, bit-reversed for Deflate's least-significant-bit-first order.
pub(super) fn codes(lengths: &[u8]) -> Vec<u16> {
    let mut next = [0u16; 17];
    for &length in lengths {
        next[usize::from(length) + 1] += u16::from(length > 0);
    }
    for length in 1..17 {
        next[length] = (next[length] + next[length - 1]) << 1;
    }
    lengths
        .iter()
        .map(|&length| {
            if length == 0 {
                return 0;
            }
            let code = next[usize::from(length)];
            next[usize::from(length)] += 1;
            code.reverse_bits() >> (16 - length)
        })
        .collect()
}

/// Code lengths of one dynamic block and the size of the block they give.
pub(super) struct Tables {
    pub(super) literals: [u8; LITERALS],
    pub(super) distances: [u8; DISTANCES],
    /// Size of the block without the literal and distance extra bits.
    pub(super) bits: u64,
    repeats: [bool; 3],
}

impl Tables {
    pub(super) fn new(literals: &[u32; LITERALS], distances: &[u32; DISTANCES]) -> Self {
        let exact = Self::from_counts(literals, distances, literals, distances);
        let (mut smooth_literals, mut smooth_distances) = (*literals, *distances);
        smooth_for_runs(&mut smooth_literals);
        smooth_for_runs(&mut smooth_distances);
        let smooth = Self::from_counts(&smooth_literals, &smooth_distances, literals, distances);
        if smooth.bits < exact.bits {
            smooth
        } else {
            exact
        }
    }

    fn from_counts(
        shaped_literals: &[u32],
        shaped_distances: &[u32],
        literals: &[u32],
        distances: &[u32],
    ) -> Self {
        let mut tables = Self {
            literals: [0; LITERALS],
            distances: [0; DISTANCES],
            bits: 0,
            repeats: [false; 3],
        };
        code_lengths(shaped_literals, 15, &mut tables.literals);
        code_lengths(shaped_distances, 15, &mut tables.distances);
        // Some old decoders reject a block with fewer than two distance codes.
        let used = tables.distances.iter().filter(|&&length| length > 0).count();
        if used < 2 {
            let missing = 2 - used;
            tables
                .distances
                .iter_mut()
                .filter(|length| **length == 0)
                .take(missing)
                .for_each(|length| *length = 1);
        }
        let data = |counts: &[u32], lengths: &[u8]| -> u64 {
            counts.iter().zip(lengths).map(|(&n, &length)| u64::from(n) * u64::from(length)).sum()
        };
        let (repeats, header) = (0..8)
            .map(|choice| [choice & 1 != 0, choice & 2 != 0, choice & 4 != 0])
            .map(|repeats| (repeats, tables.header(repeats, None)))
            .min_by_key(|&(_, bits)| bits)
            .unwrap();
        tables.repeats = repeats;
        tables.bits =
            header + data(literals, &tables.literals) + data(distances, &tables.distances);
        tables
    }

    pub(super) fn write_header(&self, output: &mut BitWriter) {
        self.header(self.repeats, Some(output));
    }

    /// Returns the header size in bits, and writes the header if there is an output.
    fn header(&self, repeats: [bool; 3], output: Option<&mut BitWriter>) -> u64 {
        let used = |lengths: &[u8], minimum: usize| {
            lengths.iter().rposition(|&length| length > 0).map_or(minimum, |i| minimum.max(i + 1))
        };
        let literals = used(&self.literals, 257);
        let distances = used(&self.distances, 1);
        let mut lengths = [0u8; LITERALS + DISTANCES];
        lengths[..literals].copy_from_slice(&self.literals[..literals]);
        lengths[literals..literals + distances].copy_from_slice(&self.distances[..distances]);
        let lengths = &lengths[..literals + distances];

        let [use_16, use_17, use_18] = repeats;
        let mut symbols: Vec<(u8, u8)> = Vec::with_capacity(lengths.len());
        let mut position = 0;
        while position < lengths.len() {
            let value = lengths[position];
            let mut run = lengths[position..].iter().take_while(|&&length| length == value).count();
            position += run;
            if value == 0 {
                while use_18 && run >= 11 {
                    let size = run.min(138);
                    symbols.push((18, (size - 11) as u8));
                    run -= size;
                }
                while use_17 && run >= 3 {
                    let size = run.min(10);
                    symbols.push((17, (size - 3) as u8));
                    run -= size;
                }
            }
            if use_16 && run >= 4 {
                symbols.push((value, 0));
                run -= 1;
                while run >= 3 {
                    let size = run.min(6);
                    symbols.push((16, (size - 3) as u8));
                    run -= size;
                }
            }
            symbols.extend(std::iter::repeat_n((value, 0), run));
        }

        let mut counts = [0u32; 19];
        for &(symbol, _) in &symbols {
            counts[usize::from(symbol)] += 1;
        }
        let mut code_lengths_7 = [0u8; 19];
        code_lengths(&counts, 7, &mut code_lengths_7);
        let listed = CODE_LENGTH_ORDER
            .iter()
            .rposition(|&symbol| code_lengths_7[symbol] > 0)
            .map_or(4, |i| (i + 1).max(4));
        let extra = |symbol: u8| match symbol {
            16 => 2,
            17 => 3,
            18 => 7,
            _ => 0,
        };
        let bits = 14
            + 3 * listed as u64
            + (0..19u8)
                .map(|symbol| {
                    let index = usize::from(symbol);
                    u64::from(counts[index]) * u64::from(code_lengths_7[index] + extra(symbol))
                })
                .sum::<u64>();
        if let Some(output) = output {
            output.write(literals as u32 - 257, 5);
            output.write(distances as u32 - 1, 5);
            output.write(listed as u32 - 4, 4);
            for &symbol in &CODE_LENGTH_ORDER[..listed] {
                output.write(u32::from(code_lengths_7[symbol]), 3);
            }
            let codes = codes(&code_lengths_7);
            for (symbol, value) in symbols {
                let index = usize::from(symbol);
                output.write(u32::from(codes[index]), code_lengths_7[index]);
                output.write(u32::from(value), extra(symbol));
            }
        }
        bits
    }
}

/// Levels out similar neighboring counts, so that their code lengths form runs in the header.
fn smooth_for_runs(counts: &mut [u32]) {
    let Some(last) = counts.iter().rposition(|&count| count > 0) else { return };
    let counts = &mut counts[..=last];
    // Keep runs that already compress well.
    let mut keep = vec![false; counts.len()];
    let mut start = 0;
    while start < counts.len() {
        let run = counts[start..].iter().take_while(|&&count| count == counts[start]).count();
        if run >= if counts[start] == 0 { 5 } else { 7 } {
            keep[start..start + run].fill(true);
        }
        start += run;
    }
    let mut start = 0;
    let mut sum = 0u64;
    let mut limit = u64::from(counts[0]);
    for i in 0..=counts.len() {
        let ends = i == counts.len() || keep[i] || u64::from(counts[i]).abs_diff(limit) >= 4;
        if ends {
            let run = i - start;
            if run >= 4 || (run >= 3 && sum == 0) {
                let level = if sum == 0 { 0 } else { ((sum + run as u64 / 2) / run as u64).max(1) };
                counts[start..i].fill(level as u32);
            }
            start = i;
            sum = 0;
            if i < counts.len() {
                let ahead = &counts[i..counts.len().min(i + 4)];
                limit = if ahead.len() == 4 {
                    (ahead.iter().map(|&n| u64::from(n)).sum::<u64>() + 2) / 4
                } else {
                    u64::from(counts[i])
                };
            }
        }
        if i < counts.len() {
            sum += u64::from(counts[i]);
            if i + 1 - start >= 4 {
                let run = (i + 1 - start) as u64;
                limit = (sum + run / 2) / run;
            }
        }
    }
}
