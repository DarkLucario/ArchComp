//! FastLZMA2 radix-match LZMA symbol encoding and safe parser strategies.
// lzma2_enc.c: Igor Pavlov / Conor McCarthy, public domain.
// radix_get.h: Conor McCarthy, BSD-3-Clause (LICENSE-BSD).
// Upstream 967306d39daacf9a14ad923c86fa7f9c4552b59b.
use crate::{radix::{self, BuildError, Match}, range::{RangeEncoder, PROB_INIT}};
use std::sync::atomic::{AtomicBool, Ordering};
mod optimal;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Strategy { Fast, Optimal, Hybrid }
#[derive(Clone,Copy,Debug)]
pub struct Parameters { pub depth:u16, pub fast_length:usize, pub cycles:usize, pub strategy:Strategy }
impl Parameters {
    pub fn level(level:u32)->Option<Self> {
        let i=level.checked_sub(1)? as usize;
        if i>=10 {return None;}
        Some(Self {depth:[4,4,4,4,6,6,8,8,12,12][i],
            fast_length:[32,32,24,48,24,48,48,48,48,48][i],
            cycles:[1,1,1,1,1,4,4,12,12,24][i],
            strategy:if i<2 {Strategy::Fast}else if i<5 {Strategy::Optimal}else{Strategy::Hybrid}})
    }
}

const MAX_MATCH: usize = 273;
const CHUNK_TARGET: usize = 65536 - 2048;
const CHUNK_LIMIT: usize = 65536 - 32;
const LITERAL_NEXT: [usize;12] = [0,0,0,0,1,2,3,4,5,6,4,5];

struct Lengths { choice: u16, low: [u16;256], high: [u16;256] }
impl Lengths {
    fn new() -> Self { Self {choice:PROB_INIT,low:[PROB_INIT;256],high:[PROB_INIT;256]} }
    fn encode(&mut self, rc: &mut RangeEncoder, len: usize, pos: usize) {
        let n = len - 2;
        rc.bit(&mut self.choice,n>=8);
        if n<8 {rc.tree(&mut self.low[pos*16..pos*16+8],3,n as u32);}
        else {
            rc.bit(&mut self.low[0],n>=16);
            if n<16 {rc.tree(&mut self.low[pos*16+8..pos*16+16],3,(n-8) as u32);}
            else {rc.tree(&mut self.high,8,(n-16) as u32);}
        }
    }
}

struct States {
    state:usize, reps:[usize;4],
    is_match:[[u16;16];12], is_rep:[u16;12],
    g0:[u16;12], g1:[u16;12], g2:[u16;12], rep0_long:[[u16;16];12],
    literals:Vec<u16>, lengths:Lengths, rep_lengths:Lengths,
    slots:[[u16;64];4], distances:[u16;114], align:[u16;16],
}
impl States {
    fn new() -> Self {
        Self {state:0,reps:[0;4],is_match:[[PROB_INIT;16];12],is_rep:[PROB_INIT;12],
            g0:[PROB_INIT;12],g1:[PROB_INIT;12],g2:[PROB_INIT;12],rep0_long:[[PROB_INIT;16];12],
            literals:vec![PROB_INIT;0x300<<3],lengths:Lengths::new(),rep_lengths:Lengths::new(),
            slots:[[PROB_INIT;64];4],distances:[PROB_INIT;114],align:[PROB_INIT;16]}
    }
    fn literal(&mut self, rc:&mut RangeEncoder,data:&[u8],pos:usize) {
        let matched=self.state>=7;
        rc.bit(&mut self.is_match[self.state][pos&3],false);
        self.state=LITERAL_NEXT[self.state];
        let previous=if pos==0 {0}else{data[pos-1]};
        let probabilities=&mut self.literals[(previous as usize>>5)*0x300..];
        if !matched {
            rc.tree(probabilities, 8, data[pos] as u32);
            return;
        }
        let mut symbol=data[pos] as usize|0x100;
        let mut match_symbol=data[pos-self.reps[0]-1] as usize;
        let mut offset=0x100;
        while symbol<0x10000 {
            match_symbol<<=1;
            let index=offset+(match_symbol&offset)+(symbol>>8);
            rc.bit(&mut probabilities[index],symbol&0x80!=0);
            symbol<<=1;
            offset &= !(match_symbol^symbol);
        }
    }
    fn short_rep(&mut self,rc:&mut RangeEncoder,pos:usize) {
        rc.bit(&mut self.is_match[self.state][pos&3],true);
        rc.bit(&mut self.is_rep[self.state],true);
        rc.bit(&mut self.g0[self.state],false);
        rc.bit(&mut self.rep0_long[self.state][pos&3],false);
        self.state=if self.state<7 {9}else{11};
    }
    fn literal_or_rep(&mut self,rc:&mut RangeEncoder,data:&[u8],pos:usize) {
        if pos>self.reps[0] && data[pos]==data[pos-self.reps[0]-1] {self.short_rep(rc,pos);}
        else {self.literal(rc,data,pos);}
    }
    fn rep(&mut self,rc:&mut RangeEncoder,len:usize,rep:usize,pos:usize) {
        rc.bit(&mut self.is_match[self.state][pos&3],true);
        rc.bit(&mut self.is_rep[self.state],true);
        rc.bit(&mut self.g0[self.state],rep!=0);
        if rep==0 {rc.bit(&mut self.rep0_long[self.state][pos&3],true);}
        else {
            rc.bit(&mut self.g1[self.state],rep!=1);
            if rep>=2 {rc.bit(&mut self.g2[self.state],rep==3);}
            let distance=self.reps[rep];
            for i in (1..=rep).rev() {self.reps[i]=self.reps[i-1];}
            self.reps[0]=distance;
        }
        self.rep_lengths.encode(rc,len,pos&3);
        self.state=if self.state<7 {8}else{11};
    }
    fn normal(&mut self,rc:&mut RangeEncoder,len:usize,dist:usize,pos:usize) {
        rc.bit(&mut self.is_match[self.state][pos&3],true);
        rc.bit(&mut self.is_rep[self.state],false);
        self.state=if self.state<7 {7}else{10};
        self.lengths.encode(rc,len,pos&3);
        let slot=if dist<4 {dist}else{
            let high=usize::BITS-1-dist.leading_zeros();
            high as usize*2+((dist>>(high-1))&1)
        };
        rc.tree(&mut self.slots[(len-2).min(3)],6,slot as u32);
        if slot>=4 {
            let bits=slot/2-1;
            let base=(2|(slot&1))<<bits;
            let reduced=dist-base;
            if slot<14 {
                // Upstream passes a pointer one element before distances for
                // slot 4. Index the actual probabilities instead of forming it.
                let mut index=1usize;
                for shift in 0..bits {
                    let bit=(reduced>>shift)&1;
                    let probability=base+index-slot-1;
                    rc.bit(&mut self.distances[probability],bit!=0);
                    index=(index<<1)|bit;
                }
            } else {
                rc.direct((reduced>>4) as u32,(bits-4) as u32);
                rc.reverse_tree(&mut self.align,4,(reduced&15) as u32);
            }
        }
        self.reps.copy_within(0..3,1);self.reps[0]=dist;
    }
}

#[derive(Clone,Copy,Default)]
struct Candidate {len:usize,dist:usize}

enum MatchTable {
    Radix(Vec<Match>),
    Uniform { size: usize, depth: u16 },
}

impl MatchTable {
    fn at(&self, pos: usize) -> Match {
        match self {
            Self::Radix(table) => table[pos],
            Self::Uniform { size, depth } if pos != 0 && size - pos >= 2 => {
                Match { distance: 1, length: (size - pos).min(*depth as usize) as u16 }
            }
            Self::Uniform { .. } => Match::default(),
        }
    }
}

fn common_prefix(left: &[u8], right: &[u8]) -> usize {
    debug_assert_eq!(left.len(), right.len());
    let left_words = left.chunks_exact(8);
    let right_words = right.chunks_exact(8);
    let left_tail = left_words.remainder();
    let right_tail = right_words.remainder();
    let mut matched = 0;
    for (left, right) in left_words.zip(right_words) {
        let difference = u64::from_le_bytes(left.try_into().unwrap())
            ^ u64::from_le_bytes(right.try_into().unwrap());
        if difference != 0 {
            return matched + difference.trailing_zeros() as usize / 8;
        }
        matched += 8;
    }
    matched + left_tail.iter().zip(right_tail).take_while(|(a, b)| a == b).count()
}

fn match_at(data:&[u8], table:&MatchTable,depth:u16,pos:usize,next:bool)->Candidate {
    let m=table.at(pos);
    if m.length<2 {return Candidate::default();}
    if next && pos>0 && table.at(pos-1).distance==m.distance {return Candidate::default();}
    let mut len=m.length as usize;
    if m.length==depth {
        let limit=MAX_MATCH.min(data.len()-pos);
        let previous = pos - m.distance as usize;
        len += common_prefix(&data[pos + len..pos + limit], &data[previous + len..previous + limit]);
    }
    Candidate {len,dist:m.distance as usize-1}
}
fn best_rep(data:&[u8],pos:usize,reps:&[usize;4])->Candidate {
    let limit=MAX_MATCH.min(data.len()-pos);
    let mut best=Candidate::default();
    for (rep,&distance) in reps.iter().enumerate() {
        if distance>=pos {continue;}
        if best.len >= 2 && data[pos + best.len] != data[pos + best.len - distance - 1] {
            continue;
        }
        let previous = pos - distance - 1;
        let len = common_prefix(&data[pos..pos + limit], &data[previous..previous + limit]);
        if len >= 2 && len > best.len {
            best = Candidate { len, dist: rep };
            if len == limit {
                break;
            }
        }
    }
    best
}
fn highbit(value:usize)->i32 {(usize::BITS-1-value.leading_zeros()) as i32}

/// Fast parser's Zstandard-derived two-step lazy match selection.
fn encode_chunk(
    states:&mut States,rc:&mut RangeEncoder,data:&[u8],table:&MatchTable,
    depth:u16,mut pos:usize,end:usize,cancel:&AtomicBool,
)->Result<usize,BuildError> {
    let mut previous=pos;
    while pos<end && rc.output_len()<CHUNK_TARGET {
        if cancel.load(Ordering::Relaxed) {return Err(BuildError::Cancelled);}
        let mut best=match_at(data,table,depth,pos,false);
        if best.len<2 {pos+=1;continue;}
        if best.len>=5 || best.dist < [0,0,0,1<<6,1<<18][best.len] {best.dist+=4;}
        else {best.len=0;}
        let max_len=MAX_MATCH.min(data.len()-pos);
        let rep=best_rep(data,pos,&states.reps);
        let immediate=rep.len>=max_len || best.len>=max_len;
        if rep.len>=max_len {best=rep;}
        else if !immediate && rep.len>=2 && (rep.len>best.len ||
            (rep.len*3) as i32-rep.dist as i32 > (best.len*3) as i32-highbit(best.dist+1)+1) {
            best=rep;
        }
        if best.len<2 {pos+=1;continue;}
        if !immediate {
            let mut next=pos+1;
            while best.len<MAX_MATCH && next<end {
                if cancel.load(Ordering::Relaxed) {return Err(BuildError::Cancelled);}
                let next_match=match_at(data,table,depth,next,true);
                if next_match.len>=2 {
                    let rep=best_rep(data,next,&states.reps);
                    if rep.len>=3 && (rep.len*3) as i32-rep.dist as i32 >
                        (best.len*3) as i32-highbit(best.dist+1)+1 {
                        best=rep;pos=next;
                    }
                    if next_match.len>=3 && next_match.dist!=best.dist &&
                        (next_match.len*4) as i32-highbit(next_match.dist+1) >
                        (best.len*4) as i32-highbit(best.dist+1)+4 {
                        best=Candidate{len:next_match.len,dist:next_match.dist+4};
                        pos=next;next+=1;continue;
                    }
                }
                next+=1;
                if next>=end {break;}
                let next_match=match_at(data,table,depth,next,true);
                if next_match.len<4 {break;}
                let rep=best_rep(data,next,&states.reps);
                if rep.len>=4 && (rep.len*4) as i32-(rep.dist>>1) as i32 >
                    (best.len*4) as i32-highbit(best.dist+1)+1 {
                    best=rep;pos=next;
                }
                if next_match.dist!=best.dist &&
                    (next_match.len*4) as i32-highbit(next_match.dist+1) >
                    (best.len*4) as i32-highbit(best.dist+1)+7 {
                    best=Candidate{len:next_match.len,dist:next_match.dist+4};
                    pos=next;next+=1;continue;
                }
                break;
            }
        }
        while previous<pos {
            if previous&4095==0 && cancel.load(Ordering::Relaxed) {return Err(BuildError::Cancelled);}
            if rc.output_len()>=CHUNK_LIMIT {return Ok(previous);}
            states.literal_or_rep(rc,data,previous);previous+=1;
        }
        if best.dist>=4 {states.normal(rc,best.len,best.dist-4,pos);}
        else {states.rep(rc,best.len,best.dist,pos);}
        pos+=best.len;previous=pos;
    }
    while previous<pos && rc.output_len()<CHUNK_LIMIT {
        states.literal_or_rep(rc,data,previous);previous+=1;
    }
    Ok(previous)
}

/// Encode one dictionary block as raw LZMA2, including its terminator.
/// Fast strategy convenience entry point. The caller must set its container's
/// dictionary size to at least the input length (minimum 4096).
pub fn encode_block(data:&[u8],depth:u16,memory_limit:usize,cancel:&AtomicBool)
    ->Result<Vec<u8>,BuildError> {
    encode_segment(data,0,Parameters{depth,fast_length:273,cycles:1,strategy:Strategy::Fast},memory_limit,cancel)
}

fn looks_incompressible(data: &[u8]) -> bool {
    const SAMPLE: usize = 4096;
    if !(32768..=131072).contains(&data.len()) {
        return false;
    }
    let last = data.len() - SAMPLE;
    let offsets = [0, last / 2, last];
    for offset in offsets {
        let mut frequencies = [0u32; 256];
        for &byte in &data[offset..offset + SAMPLE] {
            frequencies[byte as usize] += 1;
        }
        if frequencies.iter().map(|&n| n * n).sum::<u32>() > 72_000 {
            return false;
        }
    }
    // Check all three fingerprints in one traversal. Repeated data can
    // have a flat histogram and still compress well.
    let [first, middle, end] = offsets.map(|offset| {
        u64::from_ne_bytes(data[offset..offset + 8].try_into().unwrap())
    });
    !data.windows(8).enumerate().any(|(position, bytes)| {
        let word = u64::from_ne_bytes(bytes.try_into().unwrap());
        (word == first && position != 0)
            || (word == middle && position != last / 2)
            || (word == end && position != last)
    })
}

fn write_raw(out: &mut Vec<u8>, bytes: &[u8], reset_dictionary: bool, cancel: &AtomicBool) -> Result<(), BuildError> {
    for (index, chunk) in bytes.chunks(65536).enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err(BuildError::Cancelled);
        }
        out.push(if reset_dictionary && index == 0 { 1 } else { 2 });
        out.extend_from_slice(&((chunk.len() - 1) as u16).to_be_bytes());
        out.extend_from_slice(chunk);
    }
    Ok(())
}

fn deeper_matches_help(data: &[u8]) -> bool {
    const SAMPLE: usize = 8192;
    const BUCKET_BITS: u32 = 11;
    const BUCKETS: usize = 1 << BUCKET_BITS;
    if data.len() < SAMPLE * 2 {
        return false;
    }
    let last = data.len() - SAMPLE;
    for start in [0, last / 2, last] {
        let sample = &data[start..start + SAMPLE];
        let mut prefixes = [u16::MAX; BUCKETS];
        let mut longer = [u16::MAX; BUCKETS];
        let mut opportunities = 0;
        for (pos, word) in sample.windows(6).enumerate() {
            let prefix = u32::from_le_bytes(word[..4].try_into().unwrap());
            let suffix = u16::from_le_bytes([word[4], word[5]]) as u32;
            let short_hash = prefix.wrapping_mul(0x9e37_79b1) >> (32 - BUCKET_BITS);
            let long_hash = (prefix ^ suffix.rotate_left(11)).wrapping_mul(0x85eb_ca6b)
                >> (32 - BUCKET_BITS);
            let nearest = std::mem::replace(&mut prefixes[short_hash as usize], pos as u16) as usize;
            let earlier = std::mem::replace(&mut longer[long_hash as usize], pos as u16) as usize;
            // A farther match justifies deeper search when it extends beyond
            // the nearest four-byte match.
            if earlier < nearest && nearest < pos
                && sample[nearest..nearest + 4] == word[..4]
                && sample[nearest + 4..nearest + 6] != word[4..6]
                && sample[earlier..earlier + 6] == *word
            {
                opportunities += 1;
                if opportunities == 4 {
                    return true;
                }
            }
        }
    }
    false
}

/// Encode the suffix after `start`, retaining the prefix only as dictionary
/// history. Prefix length must have the same modulo-four position as the stream.
/// A zero prefix resets the decoder dictionary; a nonzero prefix resets models.
pub fn encode_segment(data:&[u8],start:usize,mut parameters:Parameters,memory_limit:usize,cancel:&AtomicBool)
    ->Result<Vec<u8>,BuildError> {
    if start>data.len() || !(2..=273).contains(&parameters.fast_length) || !(1..=512).contains(&parameters.cycles) {return Err(BuildError::InputTooLarge);}
    // Reserve space for the output, states and range buffer in addition to the
    // matcher. Reject impossible limits before allocating the large tables.
    let reserve=data.len().checked_add(data.len()/32768*3)
        .and_then(|n|n.checked_add(1<<20)).ok_or(BuildError::MemoryLimit)?;
    let hybrid_budget=if parameters.strategy==Strategy::Hybrid {data.len().checked_mul(4).and_then(|n|n.checked_add(65536)).ok_or(BuildError::MemoryLimit)?}else{0};
    let matcher_budget=memory_limit.checked_sub(reserve).and_then(|n|n.checked_sub(hybrid_budget)).ok_or(BuildError::MemoryLimit)?;
    let raw_prefix = if start == 0 && (data.len() <= 2 || looks_incompressible(data)) {
        data.len()
    } else if start == 0 && data.len() > 65536 && looks_incompressible(&data[..65536]) {
        // Keep raw bytes in the match dictionary for the rest of the block.
        65536
    } else {
        0
    };
    if raw_prefix != 0 && raw_prefix == data.len() {
        if !(2..=254).contains(&parameters.depth) || parameters.depth % 2 != 0 {
            return Err(BuildError::InvalidDepth);
        }
        let mut out = Vec::new();
        out.try_reserve_exact(data.len() + 3 * data.len().div_ceil(65536) + 1)
            .map_err(|_| BuildError::Allocation)?;
        write_raw(&mut out, data, true, cancel)?;
        out.push(0);
        return Ok(out);
    }
    if parameters.strategy != Strategy::Fast
        && matches!(parameters.depth, 6 | 8 | 12)
        && !deeper_matches_help(data)
    {
        parameters.depth = 4;
    }
    let depth = parameters.depth;
    let uniform = data.len() >= 4096 && data.iter().all(|&byte| byte == data[0]);
    let table = if uniform && (2..=254).contains(&depth) && depth % 2 == 0 {
        MatchTable::Uniform { size: data.len(), depth }
    } else if depth == 4 && parameters.strategy != Strategy::Hybrid && data.len() >= 256 * 1024 {
        MatchTable::Radix(radix::build_fast(data, matcher_budget, cancel)?)
    } else {
        MatchTable::Radix(radix::build(data, depth, matcher_budget, cancel)?)
    };
    let hybrid=if parameters.strategy==Strategy::Hybrid && !uniform {Some(optimal::HashChain::new(data,cancel)?)}else{None};
    let mut out=Vec::new();
    out.try_reserve_exact(reserve).map_err(|_|BuildError::Allocation)?;
    let mut states=States::new();
    write_raw(&mut out, &data[..raw_prefix], true, cancel)?;
    let mut pos=start.max(raw_prefix);
    let mut reset=true;
    while pos<data.len() {
        if cancel.load(Ordering::Relaxed) {return Err(BuildError::Cancelled);}
        let remaining = &data[pos..];
        if pos != 0 && looks_incompressible(remaining) {
            // A flat suffix can still match earlier dictionary bytes. Sample
            // the matcher before bypassing range encoding.
            let samples = (pos..data.len()).step_by(64);
            if samples.clone().filter(|&at| table.at(at).length >= 4).count() < samples.len().div_ceil(32) {
                write_raw(&mut out, remaining, false, cancel)?;
                break;
            }
        }
        let start=pos;
        let mut rc=RangeEncoder::new();
        if pos==0 {states.literal(&mut rc,data,0);pos+=1;}
        // Leave enough room for a maximum-length match at the chunk boundary.
        let end=data.len().min(start+(1<<21)-MAX_MATCH);
        pos=if parameters.strategy==Strategy::Fast {
            encode_chunk(&mut states,&mut rc,data,&table,depth,pos,end,cancel)?
        } else {optimal::encode_chunk(&mut states,&mut rc,data,&table,hybrid.as_ref(),parameters,pos,end,cancel)?};
        let compressed=rc.finish();
        let size=pos-start;
        assert!(size>0 && size<=1<<21);
        if compressed.len()<size && compressed.len()<=65536 {
            let n=size-1;
            let control=if start==0 {0xe0}else if reset {0xc0}else{0x80};
            out.push(control|((n>>16) as u8));
            out.extend_from_slice(&(n as u16).to_be_bytes());
            out.extend_from_slice(&((compressed.len()-1) as u16).to_be_bytes());
            if reset {out.push(0x5d);}// lc=3,lp=0,pb=2
            out.extend_from_slice(&compressed);
            reset=false;
        } else {
            write_raw(&mut out, &data[start..pos], start == 0, cancel)?;
            states=States::new();reset=true;
        }
    }
    if cancel.load(Ordering::Relaxed) {return Err(BuildError::Cancelled);}
    out.push(0);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deeper_search_detects_competing_matches() {
        assert!(!deeper_matches_help(&b"abcdefghijklmnop".repeat(1024)));
        assert!(deeper_matches_help(&b"abcd12--abcd34++".repeat(1024)));
    }
    use std::io::Read;
    fn roundtrip(data:&[u8],depth:u16) {
        let bytes=encode_block(data,depth,256<<20,&AtomicBool::new(false)).unwrap();
        let dictionary=(data.len().max(4096)).next_power_of_two() as u32;
        let mut decoded=Vec::new();
        lzma_rust2::Lzma2Reader::new(&bytes[..],dictionary,None).read_to_end(&mut decoded).unwrap();
        assert_eq!(decoded,data);
    }
    #[test]
    fn fast_parser_roundtrips_boundaries_and_patterns() {
        for len in [0,1,2,3,273,65535,65536,65537,131073] {
            roundtrip(&vec![b'a';len],16);
            roundtrip(&(0..len).map(|i|(i%251) as u8).collect::<Vec<_>>(),32);
        }
    }
    #[test]
    fn incompressible_and_mixed_chunks() {
        let mut seed=7654321u32;
        let mut data:Vec<u8>=(0..200000).map(|_| {
            seed^=seed<<13;seed^=seed>>17;seed^=seed<<5;seed as u8
        }).collect();
        roundtrip(&data,16);
        data.extend_from_slice(&vec![42;200000]);
        let tail=data[..200000].to_vec();data.extend_from_slice(&tail);
        roundtrip(&data,32);
    }

    #[test]
    fn compressed_suffix_can_reference_raw_prefix() {
        let mut seed = 0x12345678u32;
        let mut data: Vec<u8> = (0..65536).map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as u8
        }).collect();
        data.extend_from_within(..);
        let encoded = encode_block(&data, 4, 256 << 20, &AtomicBool::new(false)).unwrap();
        assert_eq!(&encoded[..3], &[1, 255, 255]);
        assert!(encoded.len() < 70000);
        roundtrip(&data, 4);
    }
}
