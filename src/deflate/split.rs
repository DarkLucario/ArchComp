//! Block splitting.

use super::tokens::{Counts, Token};

const TOKENS_PER_CHECKPOINT: usize = 512;
const MINIMUM_SPLIT_TOKENS: usize = 32;

/// Chooses token positions where starting a new block pays for its header.
pub(super) fn split_points(tokens: &[Token]) -> Vec<usize> {
    let mut checkpoints = vec![Counts::EMPTY];
    for chunk in tokens.chunks(TOKENS_PER_CHECKPOINT) {
        let mut counts = checkpoints.last().unwrap().clone();
        chunk.iter().for_each(|&token| counts.add(token));
        checkpoints.push(counts);
    }
    let up_to = |position: usize| {
        let index = position / TOKENS_PER_CHECKPOINT;
        let mut counts = checkpoints[index].clone();
        let rest = &tokens[index * TOKENS_PER_CHECKPOINT..position];
        rest.iter().for_each(|&token| counts.add(token));
        counts
    };
    let subtract = |a: &Counts, b: &Counts| a.combine(b, |a, b| a - b);

    let mut splits = Vec::new();
    let mut ranges = vec![(0, tokens.len())];
    while let Some((start, end)) = ranges.pop() {
        if end - start < 2 * MINIMUM_SPLIT_TOKENS {
            continue;
        }
        let (before, after) = (up_to(start), up_to(end));
        let whole = subtract(&after, &before).tables().1;
        let cost = |position: usize| {
            let middle = up_to(position);
            subtract(&middle, &before).tables().1 + subtract(&after, &middle).tables().1
        };
        // Sample the range, then narrow it around the best point.
        const SAMPLES: usize = 9;
        let (mut low, mut high) = (start + MINIMUM_SPLIT_TOKENS, end - MINIMUM_SPLIT_TOKENS);
        let mut best = (u64::MAX, low);
        loop {
            let step = ((high - low) / (SAMPLES + 1)).max(1);
            let points = (1..=SAMPLES).map(|i| low + i * step).filter(|&point| point <= high);
            let found = points.map(|point| (cost(point), point)).min().unwrap_or(best);
            if found.0 >= best.0 {
                break;
            }
            best = found;
            if step == 1 {
                break;
            }
            low = low.max(best.1 - step);
            high = high.min(best.1 + step);
        }
        if best.0 < whole {
            splits.push(best.1);
            ranges.push((start, best.1));
            ranges.push((best.1, end));
        }
    }
    splits.sort_unstable();
    splits
}
