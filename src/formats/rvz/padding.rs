//! Pseudorandom disc padding, which RVZ stores as a seed.
//!
//! GameCube and Wii mastering fills unused space from a lagged Fibonacci generator that restarts
//! with a new 17-word seed at every 32 KiB of the disc. Each output word is the XOR of the words
//! 32 and 521 places before it. That relation finds padding without reading the file system, and
//! running it backwards recovers the seed.

use std::ops::Range;

/// The generator restarts at each multiple of this disc offset.
const BLOCK: usize = 0x8000;
const LONG_LAG: usize = 521;
const SHORT_LAG: usize = 32;
const SEED_WORDS: usize = 17;
/// The generator discards this many rounds before its first output word.
const WARM_UP: usize = 4 * LONG_LAG;
/// Consecutive nonzero words that must fit the relation before a seed is computed.
const MINIMUM_MATCHES: usize = 8;
const PADDING_FLAG: u32 = 1 << 31;

type Seed = [u32; SEED_WORDS];

/// Rewrites a chunk as literal and padding records. The chunk must start on a block boundary.
///
/// Returns `None` if the chunk has no padding.
pub(super) fn pack(chunk: &[u8]) -> Option<Vec<u8>> {
    let mut packed = Vec::new();
    let mut literal = 0;
    for (index, block) in chunk.chunks(BLOCK).enumerate() {
        for (range, seed) in find(block) {
            let start = index * BLOCK + range.start;
            push_literal(&mut packed, &chunk[literal..start]);
            packed.extend_from_slice(&(range.len() as u32 | PADDING_FLAG).to_be_bytes());
            packed.extend(seed.iter().flat_map(|word| word.to_be_bytes()));
            literal = start + range.len();
        }
    }
    if literal == 0 {
        return None;
    }
    push_literal(&mut packed, &chunk[literal..]);
    Some(packed)
}

fn push_literal(packed: &mut Vec<u8>, bytes: &[u8]) {
    if !bytes.is_empty() {
        packed.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
        packed.extend_from_slice(bytes);
    }
}

fn find(block: &[u8]) -> Vec<(Range<usize>, Seed)> {
    let (words, _) = block.as_chunks::<4>();
    let words: Vec<u32> = words.iter().map(|word| u32::from_be_bytes(*word)).collect();
    let mut found: Vec<(Range<usize>, Seed)> = Vec::new();
    let mut run_start = LONG_LAG;
    let mut matches = 0;
    let mut position = LONG_LAG;
    while position < words.len() {
        let word = words[position];
        if word != words[position - LONG_LAG] ^ words[position - SHORT_LAG] {
            run_start = position + 1;
            matches = 0;
        } else if word != 0 {
            matches += 1;
        }
        position += 1;
        if matches < MINIMUM_MATCHES {
            continue;
        }
        let window = run_start - LONG_LAG;
        if let Some((seed, stream)) = recover(&words[window..run_start], window) {
            let limit = found.last().map_or(0, |(range, _)| range.end);
            let anchor = window * 4;
            let same = |(a, b): &(&u8, &u8)| a == b;
            let before = block[limit..anchor].iter().rev();
            let before = before.zip(stream[limit..anchor].iter().rev()).take_while(same).count();
            let after = block[anchor..].iter().zip(&stream[anchor..]).take_while(same).count();
            let end = anchor + after;
            found.push((anchor - before..end, seed));
            position = end.div_ceil(4) + LONG_LAG;
        }
        run_start = position;
        matches = 0;
    }
    found
}

/// Computes the seed from 521 padding words at `offset` words into a block, and the block's bytes.
fn recover(window: &[u32], offset: usize) -> Option<(Seed, Vec<u8>)> {
    let origin = WARM_UP + offset;
    let mut stream = vec![0; WARM_UP + BLOCK / 4];
    stream[origin..origin + LONG_LAG].copy_from_slice(window);
    for i in (0..origin).rev() {
        stream[i] = stream[i + LONG_LAG] ^ stream[i + LONG_LAG - SHORT_LAG];
    }
    let mut seed = [0; SEED_WORDS];
    for (i, word) in seed.iter_mut().enumerate() {
        // The initial state shifts bits 18 to 25 down and loses bits 16 and 17. The seed expansion
        // copied both into later words.
        let lost = (stream[i + 16] ^ stream[i + 15]) << 9 & 0x0003_0000;
        *word = stream[i] & 0xff00_ffff | stream[i] << 2 & 0x00fc_0000 | lost;
    }
    if expand(&seed) != stream[..LONG_LAG] {
        return None;
    }
    for i in LONG_LAG..stream.len() {
        stream[i] = stream[i - LONG_LAG] ^ stream[i - SHORT_LAG];
    }
    Some((seed, stream[WARM_UP..].iter().flat_map(|word| word.to_be_bytes()).collect()))
}

fn expand(seed: &Seed) -> [u32; LONG_LAG] {
    let mut state = [0; LONG_LAG];
    state[..SEED_WORDS].copy_from_slice(seed);
    for i in SEED_WORDS..LONG_LAG {
        state[i] = state[i - 17] << 23 ^ state[i - 16] >> 9 ^ state[i - 1];
    }
    state.map(|word| word & 0xff00_ffff | word >> 2 & 0x00ff_0000)
}
