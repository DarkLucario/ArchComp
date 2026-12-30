//! Near-optimal Deflate encoding.
//!
//! Every match is found once and cached. Each block is then parsed repeatedly along its cheapest
//! path, with symbol costs taken from the previous parse, until the size stops improving.

use super::{
    bits::BitWriter,
    huffman::{codes, Tables},
    split::split_points,
    tokens::{
        distance_symbol, fixed_literal_length, length_symbol, Costs, Counts, Token, END_OF_BLOCK,
        MAXIMUM_MATCH, MINIMUM_MATCH,
    },
};

pub(crate) const WINDOW: usize = 32 * 1024;
const HASH_BITS: u32 = 15;
const NONE: u32 = u32::MAX;
const STORED_LIMIT: usize = 65535;

/// How much work to spend. More of each never affects the decoded bytes.
#[derive(Clone, Copy)]
pub(crate) struct Effort {
    /// Earlier positions checked for each match.
    pub(crate) chain: usize,
    /// Parses of each block.
    pub(crate) passes: usize,
}

enum Encoding {
    Stored,
    Fixed,
    Dynamic(Box<Tables>),
}

struct Block {
    start: usize,
    end: usize,
    tokens: Vec<Token>,
    encoding: Encoding,
    bits: u64,
}

/// Compressed blocks that still need their place in a stream, since stored data is byte-aligned.
pub(crate) enum Piece {
    Bits(BitWriter),
    Stored { last: bool, bytes: Vec<u8> },
}

pub(crate) fn join(output: &mut BitWriter, pieces: &[Piece]) {
    for piece in pieces {
        match piece {
            Piece::Bits(bits) => output.append(bits),
            Piece::Stored { last, bytes } => {
                let mut chunks = bytes.chunks(STORED_LIMIT).peekable();
                while let Some(chunk) = chunks.next() {
                    output.write(u32::from(*last && chunks.peek().is_none()), 3);
                    output.align();
                    let size = chunk.len() as u16;
                    output.extend(&size.to_le_bytes());
                    output.extend(&(!size).to_le_bytes());
                    output.extend(chunk);
                }
            }
        }
    }
}

pub(crate) struct Encoder {
    effort: Effort,
    head: Vec<u32>,
    previous: Vec<u32>,
    /// Matches of each position in order of length, as (length, distance).
    matches: Vec<(u16, u16)>,
    match_starts: Vec<u32>,
    costs: Vec<u32>,
    steps: Vec<Token>,
    random: u32,
}

impl Encoder {
    pub(crate) fn new(effort: Effort) -> Self {
        Self {
            effort,
            head: vec![NONE; 1 << HASH_BITS],
            previous: Vec::new(),
            matches: Vec::new(),
            match_starts: Vec::new(),
            costs: Vec::new(),
            steps: Vec::new(),
            random: 1,
        }
    }

    /// Compresses one complete stream.
    pub(crate) fn encode(&mut self, data: &[u8]) -> Vec<u8> {
        let mut output = BitWriter::default();
        join(&mut output, &self.encode_segment(data, 0, true));
        output.align();
        output.take()
    }

    /// Compresses `data[start..]`. The bytes before it are history that matches can refer to.
    pub(crate) fn encode_segment(&mut self, data: &[u8], start: usize, last: bool) -> Vec<Piece> {
        let start = start.min(data.len());
        let data = &data[start.saturating_sub(WINDOW)..];
        let start = start.min(WINDOW);
        self.random = 1;
        self.find_matches(data, start);

        let rough = self.parse(data, start, start, data.len(), &Costs::fixed());
        let rough = self.improve(data, start, start, data.len(), rough, 2);
        // Better parses move the best split points, so short inputs alone keep the first ones.
        let resplit = data.len() - start > 4096;
        let passes = if resplit { self.effort.passes.min(4) } else { self.effort.passes };
        let mut blocks = self.blocks(data, start, rough, passes);
        if resplit {
            let tokens = blocks.into_iter().flat_map(|block| block.tokens).collect();
            blocks = self.blocks(data, start, tokens, self.effort.passes);
        }
        write_blocks(data, blocks, last)
    }

    fn blocks(
        &mut self,
        data: &[u8],
        start: usize,
        tokens: Vec<Token>,
        passes: usize,
    ) -> Vec<Block> {
        let mut splits = split_points(&tokens);
        splits.push(tokens.len());
        let mut blocks = Vec::new();
        let (mut first, mut position) = (0, start);
        for split in splits {
            let tokens = &tokens[first..split];
            let size: usize = tokens.iter().map(|token| usize::from(token.length.max(1))).sum();
            let end = position + size;
            blocks.push(self.optimize(data, start, position, end, tokens.to_vec(), passes));
            (first, position) = (split, end);
        }
        blocks
    }

    fn optimize(
        &mut self,
        data: &[u8],
        base: usize,
        start: usize,
        end: usize,
        tokens: Vec<Token>,
        passes: usize,
    ) -> Block {
        let tokens = self.improve(data, base, start, end, tokens, passes);
        let counts = Counts::of(&tokens);
        let (tables, bits) = counts.tables();
        let mut block =
            Block { start, end, tokens, encoding: Encoding::Dynamic(Box::new(tables)), bits };
        // Fixed codes only win in short blocks, where they save the header.
        if end - start <= 4096 {
            let tokens = self.parse(data, base, start, end, &Costs::fixed());
            let bits = Counts::of(&tokens).fixed_bits();
            if bits < block.bits {
                block = Block { start, end, tokens, encoding: Encoding::Fixed, bits };
            }
        }
        let chunks = (end - start).div_ceil(STORED_LIMIT).max(1) as u64;
        let stored = 8 * (end - start) as u64 + chunks * (3 + 7 + 32);
        if stored < block.bits {
            block.encoding = Encoding::Stored;
            block.bits = stored;
        }
        block
    }

    /// Parses again with costs from the last parse and returns the smallest result.
    fn improve(
        &mut self,
        data: &[u8],
        base: usize,
        start: usize,
        end: usize,
        tokens: Vec<Token>,
        passes: usize,
    ) -> Vec<Token> {
        let counts = Counts::of(&tokens);
        let mut best = (counts.tables().1, tokens);
        let as_floats = |counts: &Counts| {
            (counts.literals.map(|n| n as f32), counts.distances.map(|n| n as f32))
        };
        let mut model = as_floats(&counts);
        let mut best_model = model;
        let mut last_bits = 0;
        let mut shaken = false;
        for pass in 0..passes {
            let mut costs = model;
            costs.0[END_OF_BLOCK] = 1.0;
            let costs = Costs::entropy(&costs.0, &costs.1);
            let tokens = self.parse(data, base, start, end, &costs);
            let counts = Counts::of(&tokens);
            let bits = counts.tables().1;
            let new_model = as_floats(&counts);
            if bits < best.0 {
                best = (bits, tokens);
                best_model = new_model;
            }
            if bits == last_bits && pass > 3 {
                // The parse settled. Disturb the best costs to look for another minimum.
                model = best_model;
                self.shake(&mut model.0);
                self.shake(&mut model.1);
                shaken = true;
            } else if shaken {
                let blend = |new: &[f32], old: &mut [f32]| {
                    old.iter_mut().zip(new).for_each(|(old, new)| *old = new + *old * 0.5);
                };
                blend(&new_model.0, &mut model.0);
                blend(&new_model.1, &mut model.1);
            } else {
                model = new_model;
            }
            last_bits = bits;
        }
        best.1
    }

    fn shake(&mut self, counts: &mut [f32]) {
        for i in 0..counts.len() {
            if self.next_random().is_multiple_of(3) {
                counts[i] = counts[self.next_random() as usize % counts.len()];
            }
        }
    }

    fn next_random(&mut self) -> u32 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 17;
        self.random ^= self.random << 5;
        self.random
    }

    /// Records the shortest distance for every match length at each position from `start`.
    fn find_matches(&mut self, data: &[u8], start: usize) {
        self.head.fill(NONE);
        self.previous.clear();
        self.previous.resize(data.len(), NONE);
        self.matches.clear();
        self.match_starts.clear();
        for position in 0..data.len() {
            if position >= start {
                self.match_starts.push(self.matches.len() as u32);
            }
            let Some(&[a, b, c]) = data[position..].first_chunk::<3>() else { continue };
            let key = u32::from_le_bytes([a, b, c, 0]);
            let slot = (key.wrapping_mul(0x9e37_79b1) >> (32 - HASH_BITS)) as usize;
            let mut candidate = self.head[slot];
            self.previous[position] = candidate;
            self.head[slot] = position as u32;
            if position < start {
                continue;
            }
            let limit = MAXIMUM_MATCH.min(data.len() - position);
            let here = &data[position..position + limit];
            let mut best = MINIMUM_MATCH - 1;
            for _ in 0..self.effort.chain {
                if candidate == NONE || position - candidate as usize > WINDOW {
                    break;
                }
                let earlier = &data[candidate as usize..candidate as usize + limit];
                if earlier[best] == here[best] && earlier[..2] == here[..2] {
                    let length = common_prefix(earlier, here);
                    if length > best {
                        best = length;
                        self.matches.push((length as u16, (position - candidate as usize) as u16));
                        if length == limit {
                            break;
                        }
                    }
                }
                candidate = self.previous[candidate as usize];
            }
        }
        self.match_starts.push(self.matches.len() as u32);
    }

    /// Finds the cheapest tokens for `data[start..end]`. `base` is where the cached matches start.
    fn parse(
        &mut self,
        data: &[u8],
        base: usize,
        start: usize,
        end: usize,
        costs: &Costs,
    ) -> Vec<Token> {
        let size = end - start;
        self.costs.clear();
        self.costs.resize(size + 1, u32::MAX);
        self.costs[0] = 0;
        self.steps.clear();
        self.steps.resize(size + 1, Token::default());
        let mut i = 0;
        while i < size {
            let cost = self.costs[i];
            let byte = data[start + i];
            let next = cost + costs.literals[usize::from(byte)];
            if next < self.costs[i + 1] {
                self.costs[i + 1] = next;
                self.steps[i + 1] = Token { length: 0, value: u16::from(byte) };
            }
            let index = start - base + i;
            let range = self.match_starts[index] as usize..self.match_starts[index + 1] as usize;
            let matches = &self.matches[range];
            if let Some(&(length, distance)) = matches.last() {
                // Nothing beats a match of the maximum length by much, and long runs would
                // otherwise cost hundreds of steps for each byte.
                let next = i + usize::from(length);
                if usize::from(length) == MAXIMUM_MATCH && next <= size {
                    let symbol = distance_symbol(usize::from(distance)).0;
                    let total = cost + costs.lengths[MAXIMUM_MATCH] + costs.distances[symbol];
                    if total < self.costs[next] {
                        self.costs[next] = total;
                        self.steps[next] = Token { length, value: distance };
                    }
                    i = next;
                    continue;
                }
            }
            let limit = MAXIMUM_MATCH.min(size - i);
            let mut shortest = MINIMUM_MATCH;
            for &(length, distance) in matches {
                let longest = usize::from(length).min(limit);
                if longest < shortest {
                    break;
                }
                let base_cost = cost + costs.distances[distance_symbol(usize::from(distance)).0];
                let targets = self.costs[i + shortest..=i + longest].iter_mut();
                let steps = self.steps[i + shortest..=i + longest].iter_mut();
                let lengths = costs.lengths[shortest..=longest].iter().zip(shortest..);
                for ((target, step), (&length_cost, length)) in targets.zip(steps).zip(lengths) {
                    let next = base_cost + length_cost;
                    if next < *target {
                        *target = next;
                        *step = Token { length: length as u16, value: distance };
                    }
                }
                shortest = longest + 1;
            }
            i += 1;
        }
        let mut tokens = Vec::with_capacity(size / 4);
        let mut position = size;
        while position > 0 {
            let token = self.steps[position];
            position -= usize::from(token.length.max(1));
            tokens.push(token);
        }
        tokens.reverse();
        tokens
    }
}

fn common_prefix(a: &[u8], b: &[u8]) -> usize {
    let (a_words, _) = a.as_chunks::<8>();
    let (b_words, _) = b.as_chunks::<8>();
    for (index, (x, y)) in a_words.iter().zip(b_words).enumerate() {
        let difference = u64::from_le_bytes(*x) ^ u64::from_le_bytes(*y);
        if difference != 0 {
            return index * 8 + difference.trailing_zeros() as usize / 8;
        }
    }
    let done = a_words.len() * 8;
    done + a[done..].iter().zip(&b[done..]).take_while(|(x, y)| x == y).count()
}

fn write_blocks(data: &[u8], blocks: Vec<Block>, last: bool) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let count = blocks.len();
    for (index, block) in blocks.into_iter().enumerate() {
        let last = last && index + 1 == count;
        let (kind, literals, distances) = match &block.encoding {
            Encoding::Stored => {
                pieces.push(Piece::Stored { last, bytes: data[block.start..block.end].to_vec() });
                continue;
            }
            Encoding::Fixed => (1, (0..288).map(fixed_literal_length).collect(), vec![5; 32]),
            Encoding::Dynamic(tables) => (2, tables.literals.to_vec(), tables.distances.to_vec()),
        };
        if !matches!(pieces.last(), Some(Piece::Bits(_))) {
            pieces.push(Piece::Bits(BitWriter::default()));
        }
        let Some(Piece::Bits(output)) = pieces.last_mut() else { unreachable!() };
        output.write(u32::from(last) | kind << 1, 3);
        if let Encoding::Dynamic(tables) = &block.encoding {
            tables.write_header(output);
        }
        write_tokens(output, &block.tokens, &literals, &distances);
    }
    pieces
}

fn write_tokens(output: &mut BitWriter, tokens: &[Token], literals: &[u8], distances: &[u8]) {
    let (literal_codes, distance_codes) = (codes(literals), codes(distances));
    for token in tokens {
        let value = usize::from(token.value);
        if token.length == 0 {
            output.write(u32::from(literal_codes[value]), literals[value]);
            continue;
        }
        let (symbol, extra, bits) = length_symbol(usize::from(token.length));
        output.write(u32::from(literal_codes[symbol]), literals[symbol]);
        output.write(bits, extra);
        let (symbol, extra, bits) = distance_symbol(value);
        output.write(u32::from(distance_codes[symbol]), distances[symbol]);
        output.write(bits, extra);
    }
    output.write(u32::from(literal_codes[END_OF_BLOCK]), literals[END_OF_BLOCK]);
}
