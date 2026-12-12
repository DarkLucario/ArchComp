// Copyright (c) 2018-present Conor McCarthy.
// Rust adaptation: Archbox contributors. BSD-3-Clause; see LICENSE-BSD.
// Derived from RMF_initReference / RMF_recurseListsReference in radix_engine.h.
// Upstream revision: 967306d39daacf9a14ad923c86fa7f9c4552b59b.

use std::sync::atomic::{AtomicBool, Ordering};

const NONE: u32 = u32::MAX;
const HEADS: usize = 1 << 16;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Match {
    /// Backward distance (one means the preceding byte). Zero means no match.
    pub distance: u32,
    pub length: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildError {
    Cancelled,
    InvalidDepth,
    InputTooLarge,
    MemoryLimit,
    Allocation,
}

#[derive(Clone, Copy)]
struct Head {
    link: u32,
    count: u32,
    depth: u16,
}

fn small_four_byte_table(data: &[u8], cancel: &AtomicBool) -> Result<Option<Vec<Match>>, BuildError> {
    let mut heads = Vec::new();
    heads.try_reserve_exact(HEADS).map_err(|_| BuildError::Allocation)?;
    heads.resize(HEADS, NONE);
    let mut links = Vec::new();
    links.try_reserve_exact(data.len()).map_err(|_| BuildError::Allocation)?;
    let mut matches = Vec::new();
    matches.try_reserve_exact(data.len()).map_err(|_| BuildError::Allocation)?;
    let mut comparisons = 0;
    for (i, bytes) in data.windows(2).enumerate() {
        if i & 1023 == 0 && cancel.load(Ordering::Relaxed) {
            return Err(BuildError::Cancelled);
        }
        let key = u16::from_ne_bytes([bytes[0], bytes[1]]) as usize;
        let mut previous = std::mem::replace(&mut heads[key], i as u32);
        links.push(previous);
        let mut best = Match::default();
        let limit = 4.min(data.len() - i);
        while previous != NONE {
            comparisons += 1;
            if comparisons > 4 * data.len() {
                // Let the radix partition handle inputs with long collision chains.
                return Ok(None);
            }
            let j = previous as usize;
            let mut length = 2;
            while length < limit && data[i + length] == data[j + length] {
                length += 1;
            }
            if length > best.length as usize {
                best = Match { distance: (i - j) as u32, length: length as u16 };
            }
            if length == limit {
                break;
            }
            previous = links[j];
        }
        matches.push(best);
    }
    matches.resize(data.len(), Match::default());
    Ok(Some(matches))
}

/// Keep the latest position per four-byte hash and verify the bytes on a hit.
/// A collision can hide an older match, so retain the two-byte lookup as well.
pub(crate) fn build_fast(data: &[u8], memory_limit: usize, cancel: &AtomicBool) -> Result<Vec<Match>, BuildError> {
    const HASH_BITS: u32 = 18;
    const HASH_SIZE: usize = 1 << HASH_BITS;
    if data.len() >= NONE as usize {
        return Err(BuildError::InputTooLarge);
    }
    let needed = data.len().checked_mul(std::mem::size_of::<Match>())
        .and_then(|size| size.checked_add((HEADS + HASH_SIZE) * std::mem::size_of::<u32>()))
        .ok_or(BuildError::MemoryLimit)?;
    if needed > memory_limit {
        return Err(BuildError::MemoryLimit);
    }
    let mut matches = Vec::new();
    matches.try_reserve_exact(data.len()).map_err(|_| BuildError::Allocation)?;
    let mut pairs = Vec::new();
    pairs.try_reserve_exact(HEADS).map_err(|_| BuildError::Allocation)?;
    pairs.resize(HEADS, NONE);
    let mut words = Vec::new();
    words.try_reserve_exact(HASH_SIZE).map_err(|_| BuildError::Allocation)?;
    words.resize(HASH_SIZE, NONE);
    for (i, bytes) in data.windows(2).enumerate() {
        if i & 4095 == 0 && cancel.load(Ordering::Relaxed) {
            return Err(BuildError::Cancelled);
        }
        let pair = u16::from_le_bytes([bytes[0], bytes[1]]) as usize;
        let previous_pair = std::mem::replace(&mut pairs[pair], i as u32);
        let mut best = Match::default();
        if previous_pair != NONE {
            let previous = previous_pair as usize;
            let length = if data.get(i + 2).is_some_and(|byte| *byte == data[previous + 2]) { 3 } else { 2 };
            best = Match { distance: i as u32 - previous_pair, length };
        }
        if let Some(word) = data.get(i..i + 4) {
            let key = u32::from_le_bytes(word.try_into().unwrap());
            let hash = (key.wrapping_mul(0x9e37_79b1) >> (32 - HASH_BITS)) as usize;
            let previous = std::mem::replace(&mut words[hash], i as u32);
            if previous != NONE && word == &data[previous as usize..previous as usize + 4] {
                best = Match { distance: i as u32 - previous, length: 4 };
            }
        }
        matches.push(best);
    }
    matches.resize(data.len(), Match::default());
    Ok(matches)
}

/// Reference radix matcher, used as the correctness baseline for the buffered
/// and parallel implementations. It computes the longest previous match up to
/// `depth`, preferring the nearest occurrence when lengths tie.
///
/// The input is one dictionary block. This is NOT a streaming hash-chain
/// matcher: entire two-byte radix lists are repeatedly split by their next byte.
pub fn build(
    data: &[u8],
    depth: u16,
    memory_limit: usize,
    cancel: &AtomicBool,
) -> Result<Vec<Match>, BuildError> {
    if !(2..=254).contains(&depth) || depth % 2 != 0 {
        return Err(BuildError::InvalidDepth);
    }
    if data.len() >= NONE as usize {
        return Err(BuildError::InputTooLarge);
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(BuildError::Cancelled);
    }
    // At most 255 siblings at each depth, plus the initial 65536 lists.
    let stack_limit = HEADS + 255 * depth as usize;
    let needed = data.len().checked_mul(std::mem::size_of::<Match>() + 4)
        .and_then(|n| n.checked_add(HEADS * if depth == 4 { 16 } else { 8 }))
        .and_then(|n| n.checked_add(stack_limit * std::mem::size_of::<Head>()))
        .ok_or(BuildError::MemoryLimit)?;
    if needed > memory_limit { return Err(BuildError::MemoryLimit); }
    if depth == 4 && data.len() <= 32 * 1024 {
        if let Some(matches) = small_four_byte_table(data, cancel)? {
            return Ok(matches);
        }
    }
    fn filled<T: Clone>(len: usize, value: T) -> Result<Vec<T>, BuildError> {
        let mut v = Vec::new();
        v.try_reserve_exact(len).map_err(|_| BuildError::Allocation)?;
        v.resize(len, value);
        Ok(v)
    }
    let mut matches = filled(data.len(), Match::default())?;
    // Uniform input is a single radix chain at every depth. Resolve that chain
    // directly rather than revisiting every byte up to 254 times.
    if data.first().is_some_and(|first| data.iter().all(|byte| byte==first)) {
        for i in 1..data.len().saturating_sub(1) {
            if i&4095==0 && cancel.load(Ordering::Relaxed) {return Err(BuildError::Cancelled);}
            matches[i]=Match {distance:1,length:depth.min((data.len()-i).min(254) as u16)};
        }
        return Ok(matches);
    }
    let mut links = filled(data.len(), NONE)?;
    let mut heads = filled(HEADS, NONE)?;
    let mut counts = filled(HEADS, 0u32)?;
    let mut stack = Vec::new();
    stack.try_reserve_exact(stack_limit).map_err(|_| BuildError::Allocation)?;
    let last = data.len().saturating_sub(1);
    for offset in 0..last {
        let i = if depth == 4 { last - offset - 1 } else { offset };
        if i & 4095 == 0 && cancel.load(Ordering::Relaxed) {
            return Err(BuildError::Cancelled);
        }
        let radix = ((data[i] as usize) << 8) | data[i + 1] as usize;
        let prev = heads[radix];
        links[i] = prev;
        if depth != 4 && prev != NONE {
            matches[i] = Match { distance: i as u32 - prev, length: 2 };
        }
        heads[radix] = i as u32;
        counts[radix] += 1;
    }
    for radix in 0..HEADS {
        if counts[radix] > 1 {
            stack.push(Head { link: heads[radix], count: counts[radix], depth: 2 });
        }
    }
    let mut steps = 0usize;
    // A four-byte search can resolve both remaining depths in a single pass.
    // Stamp the two-byte suffix buckets so each group starts logically empty.
    let mut suffixes = if depth == 4 { filled(HEADS, (NONE, NONE))? } else { Vec::new() };
    while let Some(group) = stack.pop() {
        if group.depth >= depth { continue; }
        // Finish small lists in a compact local buffer. This is the same radix
        // partition result, avoiding hundreds of empty bucket initializations.
        if depth != 4 && group.count<=8 {
            let mut positions=[0usize;8];let mut next=group.link;
            for slot in &mut positions[..group.count as usize] {*slot=next as usize;next=links[next as usize];}
            for a in 0..group.count as usize {
                let i=positions[a];let limit=(depth as usize).min(data.len()-i);
                for &j in &positions[a+1..group.count as usize] {
                    let mut len=group.depth as usize;
                    while len<limit && data[i+len]==data[j+len] {len+=1;}
                    let distance=(i-j) as u32;
                    if len>matches[i].length as usize || (len==matches[i].length as usize && distance<matches[i].distance) {
                        matches[i]=Match{distance,length:len as u16};
                    }
                    if len==limit {break;}
                }
            }
            continue;
        }
        if depth == 4 {
            let mut thirds = [NONE; 256];
            let mut previous = NONE;
            let mut link = group.link;
            for _ in 0..group.count {
                steps += 1;
                if steps & 4095 == 0 && cancel.load(Ordering::Relaxed) {
                    return Err(BuildError::Cancelled);
                }
                let i = link as usize;
                let mut best = previous;
                let mut length = 2;
                if let Some(&third) = data.get(i + 2) {
                    let third_match = std::mem::replace(&mut thirds[third as usize], link);
                    if third_match != NONE {
                        best = third_match;
                        length = 3;
                    }
                    if let Some(&fourth) = data.get(i + 3) {
                        let key = u16::from_be_bytes([third, fourth]) as usize;
                        let (stamp, previous) = std::mem::replace(&mut suffixes[key], (group.link, link));
                        if stamp == group.link {
                            best = previous;
                            length = 4;
                        }
                    }
                }
                if best != NONE {
                    matches[i] = Match { distance: link - best, length };
                }
                previous = link;
                link = links[i];
            }
            continue;
        }
        let mut tails = [NONE; 256];
        let mut subheads = [NONE; 256];
        let mut sizes = [0u32; 256];
        let mut used = [0u8; 256];
        let mut used_count = 0;
        let split_again = group.depth + 1 < depth;
        let mut link = group.link;
        for _ in 0..group.count {
            steps += 1;
            if steps & 4095 == 0 && cancel.load(Ordering::Relaxed) {
                return Err(BuildError::Cancelled);
            }
            let i = link as usize;
            // Save the old list link before writing the preceding sublist node.
            let next = links[i];
            if let Some(&byte) = data.get(i + group.depth as usize) {
                let key = byte as usize;
                let prev = tails[key];
                if prev != NONE {
                    if split_again {
                        links[prev as usize] = link;
                    }
                    matches[prev as usize] = Match {
                        distance: prev - link,
                        length: group.depth + 1,
                    };
                } else if split_again {
                    subheads[key] = link;
                    used[used_count] = byte;
                    used_count += 1;
                }
                tails[key] = link;
                if split_again {
                    sizes[key] += 1;
                }
            }
            link = next;
        }
        for &byte in &used[..used_count] {
            let key = byte as usize;
            if sizes[key] > 1 {
                // The depth-first stack is bounded by 255 siblings per level.
                debug_assert!(stack.len() < stack_limit);
                stack.push(Head {
                    link: subheads[key], count: sizes[key], depth: group.depth + 1,
                });
            }
        }
    }
    if cancel.load(Ordering::Relaxed) { return Err(BuildError::Cancelled); }
    Ok(matches)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn brute(data: &[u8], depth: usize) -> Vec<Match> {
        (0..data.len()).map(|i| {
            let mut best = Match::default();
            for j in (0..i).rev() {
                let len = (0..depth.min(data.len()-i))
                    .take_while(|&k| data[i+k] == data[j+k]).count();
                if len >= 2 && len > best.length as usize {
                    best = Match {distance:(i-j) as u32, length:len as u16};
                }
            }
            best
        }).collect()
    }
    #[test]
    fn exhaustive_binary_inputs_and_all_depths() {
        let cancel = AtomicBool::new(false);
        for len in 0..=9 {
            for bits in 0..1usize<<len {
                let data:Vec<_>=(0..len).map(|i|((bits>>i)&1) as u8).collect();
                for depth in [2,4,8,16,254] {
                    assert_eq!(build(&data,depth,usize::MAX,&cancel).unwrap(),brute(&data,depth as usize),"{data:?}, depth {depth}");
                }
            }
        }
    }
    #[test]
    fn randomized_tails_repeats_and_depths() {
        let mut seed = 0x12345678u32;
        let cancel = AtomicBool::new(false);
        for alphabet in [1,2,3,16,256] {
            for len in [1,2,3,31,255,513] {
                let data:Vec<_>=(0..len).map(|_| {
                    seed^=seed<<13; seed^=seed>>17; seed^=seed<<5;
                    (seed%alphabet) as u8
                }).collect();
                for depth in (2..=254).step_by(2) {
                    assert_eq!(build(&data,depth,usize::MAX,&cancel).unwrap(),brute(&data,depth as usize));
                }
            }
        }
    }
    #[test]
    fn rejects_invalid_and_over_budget_work() {
        assert_eq!(build(b"abc",3,usize::MAX,&AtomicBool::new(false)),Err(BuildError::InvalidDepth));
        assert_eq!(build(b"abc",16,0,&AtomicBool::new(false)),Err(BuildError::MemoryLimit));
        assert_eq!(build(b"abc",16,usize::MAX,&AtomicBool::new(true)),Err(BuildError::Cancelled));
    }
}
