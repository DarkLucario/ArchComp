use std::io::Read;

use super::{
    bits::BitWriter,
    huffman::code_lengths,
    optimal::{join, Effort, Encoder},
};

const EFFORT: Effort = Effort { chain: 256, passes: 8 };

fn inflate(bytes: &[u8]) -> Vec<u8> {
    let mut decoded = Vec::new();
    flate2::read::DeflateDecoder::new(bytes).read_to_end(&mut decoded).unwrap();
    decoded
}

fn noise(size: usize, symbols: u32, mut state: u32) -> Vec<u8> {
    let next = |_| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        (state % symbols) as u8
    };
    (0..size).map(next).collect()
}

fn samples() -> Vec<Vec<u8>> {
    let mut mixed = noise(70_000, 256, 1);
    mixed.extend(vec![0; 70_000]);
    mixed.extend(b"The quick brown fox jumps over the lazy dog. ".repeat(900));
    mixed.extend(noise(40_000, 5, 2));
    mixed.extend(noise(70_000, 256, 1));
    vec![
        vec![],
        vec![7],
        vec![1, 2],
        vec![9; 3],
        vec![0; 2048],
        vec![3; 100_000],
        (0..=255).collect(),
        noise(2048, 256, 3),
        noise(2048, 2, 4),
        noise(200_000, 256, 5),
        mixed,
    ]
}

#[test]
fn streams_decode_to_their_input() {
    let mut encoder = Encoder::new(EFFORT);
    for sample in samples() {
        assert_eq!(inflate(&encoder.encode(&sample)), sample);
    }
}

#[test]
fn segments_share_history_and_join_at_any_bit() {
    let data = samples().concat();
    for size in [1000, 40_000, 150_001] {
        let mut encoder = Encoder::new(EFFORT);
        let mut output = BitWriter::default();
        for start in (0..data.len()).step_by(size) {
            let end = data.len().min(start + size);
            let pieces = encoder.encode_segment(&data[..end], start, end == data.len());
            join(&mut output, &pieces);
        }
        output.align();
        assert_eq!(inflate(&output.take()), data);
    }
}

#[test]
fn skewed_counts_respect_the_length_limit() {
    let mut counts = [0; 30];
    let (mut a, mut b) = (1, 1);
    for count in &mut counts {
        *count = a;
        (a, b) = (b, a + b);
    }
    for limit in [7, 15] {
        let mut lengths = [0; 30];
        code_lengths(&counts, limit, &mut lengths);
        assert!(lengths.iter().all(|&length| (1..=limit as u8).contains(&length)));
        let space: f64 = lengths.iter().map(|&length| 0.5f64.powi(length.into())).sum();
        assert_eq!(space, 1.0);
    }
}
