// Safe adaptation of FastLZMA2's bounded optimal parsing and hybrid hash-chain
// search. LZMA encoder algorithms by Igor Pavlov and Conor McCarthy, public domain.
// The path representation uses explicit owned nodes instead of pointer-based
// reverse chains. Price refresh and tie choices may produce different valid
// streams from the original C encoder.
use super::*;
use crate::prices::PRICES;
const NONE:u32=u32::MAX;
const WINDOW:usize=578;
fn price(prob:u16,one:bool)->u32 {PRICES[one as usize][(prob>>4) as usize] as u32}
fn tree(probs:&[u16],bits:usize,value:usize)->u32 {
    let mut index=1;let mut cost=0;
    for shift in (0..bits).rev() {let bit=(value>>shift)&1;cost+=price(probs[index],bit!=0);index=(index<<1)|bit;}
    cost
}
fn reverse(probs:&[u16],bits:usize,value:usize)->u32 {
    let mut index=1;let mut cost=0;
    for shift in 0..bits {let bit=(value>>shift)&1;cost+=price(probs[index],bit!=0);index=(index<<1)|bit;}
    cost
}
fn length(model:&Lengths,len:usize,pos:usize)->u32 {
    let n=len-2;
    if n<8 {price(model.choice,false)+tree(&model.low[pos*16..],3,n)}
    else if n<16 {price(model.choice,true)+price(model.low[0],false)+tree(&model.low[pos*16+8..],3,n-8)}
    else {price(model.choice,true)+price(model.low[0],true)+tree(&model.high,8,n-16)}
}
// The probability model stays fixed while scoring one graph.
fn length_cached(cache: &mut [(u32, u32); MAX_MATCH + 1], generation: u32, model: &Lengths, len: usize, pos: usize) -> u32 {
    let entry = &mut cache[len];
    if entry.0 != generation {
        *entry = (generation, length(model, len, pos));
    }
    entry.1
}

fn literal(s:&States,state:usize,data:&[u8],pos:usize,rep:usize)->u32 {
    let previous=if pos==0 {0}else{data[pos-1]};
    let probs=&s.literals[(previous as usize>>5)*0x300..];
    let base = price(s.is_match[state][pos & 3], false);
    if state < 7 {
        return base + tree(probs, 8, data[pos] as usize);
    }
    let mut symbol=data[pos] as usize|0x100;
    let mut matched=data[pos-rep-1] as usize;
    let mut offset=0x100;let mut cost=0;
    while symbol<0x10000 {
        matched<<=1;let index=offset+(matched&offset)+(symbol>>8);
        cost+=price(probs[index],symbol&0x80!=0);symbol<<=1;offset &= !(matched^symbol);
    }
    cost+base
}
fn rep_price(s:&States,state:usize,pos:usize,index:usize,short:bool)->u32 {
    let mut cost=price(s.is_match[state][pos&3],true)+price(s.is_rep[state],true);
    cost+=price(s.g0[state],index!=0);
    if index==0 {cost+=price(s.rep0_long[state][pos&3],!short);}
    else {cost+=price(s.g1[state],index!=1);if index>=2 {cost+=price(s.g2[state],index==3);}}
    cost
}
fn distance(s:&States,len:usize,dist:usize)->u32 {
    let slot=if dist<4 {dist}else {let high=usize::BITS-1-dist.leading_zeros();high as usize*2+((dist>>(high-1))&1)};
    let mut cost=tree(&s.slots[(len-2).min(3)],6,slot);
    if slot>=4 {
        let bits=slot/2-1;let base=(2|(slot&1))<<bits;let reduced=dist-base;
        if slot<14 {
            let mut index=1;
            for shift in 0..bits {let bit=(reduced>>shift)&1;cost+=price(s.distances[base+index-slot-1],bit!=0);index=(index<<1)|bit;}
        } else {cost+=((bits-4)*32) as u32+reverse(&s.align,4,reduced&15);}
    }
    cost
}

pub(super) struct HashChain {previous:Vec<u32>}
impl HashChain {
    pub(super) fn new(data:&[u8],cancel:&AtomicBool)->Result<Self,BuildError> {
        let mut previous=Vec::new();previous.try_reserve_exact(data.len()).map_err(|_|BuildError::Allocation)?;
        previous.resize(data.len(),NONE);let mut heads=[NONE;16384];
        for pos in 0..data.len().saturating_sub(2) {
            if pos&4095==0 && cancel.load(Ordering::Relaxed) {return Err(BuildError::Cancelled);}
            let word=u32::from_le_bytes([data[pos],data[pos+1],data[pos+2],0]);
            let hash=(word.wrapping_shl(8).wrapping_mul(506832829)>>18) as usize;
            previous[pos]=heads[hash];heads[hash]=pos as u32;
        }
        Ok(Self {previous})
    }
    fn candidates(&self,data:&[u8],pos:usize,limit:usize,main:Candidate,cycles:usize,out:&mut Vec<Candidate>) {
        let mut link=self.previous[pos];let mut longest=2;
        for _ in 0..cycles {
            if link==NONE {break;}
            let prev=link as usize;
            // A closer candidate with a shorter length can cost fewer bits than
            // the radix match. The original hybrid search stops at that match.
            if prev>=pos || (main.len>=3 && pos-prev-1>main.dist) {break;}
            let mut len=0;
            while len<limit && data[pos+len]==data[prev+len] {len+=1;}
            if len>longest {out.push(Candidate{len,dist:pos-prev-1});longest=len;if len==limit {break;}}
            link=self.previous[prev];
        }
        if main.len>=2 && main.len>longest {out.push(main);}
        else if out.is_empty() && main.len>=2 {out.push(main);}
    }
}
#[derive(Clone,Copy,Debug)]
enum Action {Literal,Rep{index:usize,len:usize},Normal{dist:usize,len:usize}}
impl Action {
    fn len(self)->usize {match self {Self::Literal=>1,Self::Rep{len,..}|Self::Normal{len,..}=>len}}
    fn advance(self,state:usize,mut reps:[usize;4])->(usize,[usize;4]) {
        let state=match self {
            Self::Literal=>LITERAL_NEXT[state],
            Self::Rep{index,len}=>{let d=reps[index];for i in (1..=index).rev(){reps[i]=reps[i-1];}reps[0]=d;
                if len==1 {if state<7{9}else{11}}else if state<7{8}else{11}},
            Self::Normal{dist,..}=>{reps.copy_within(0..3,1);reps[0]=dist;if state<7{7}else{10}},
        };(state,reps)
    }
    fn encode(self,s:&mut States,rc:&mut RangeEncoder,data:&[u8],pos:usize) {
        match self {Self::Literal=>s.literal(rc,data,pos),Self::Rep{len:1,..}=>s.short_rep(rc,pos),
            Self::Rep{index,len}=>s.rep(rc,len,index,pos),Self::Normal{dist,len}=>s.normal(rc,len,dist,pos)}
    }
}
#[derive(Clone,Copy)]
struct Node {cost:u32,state:usize,reps:[usize;4],previous:usize,action:Action}
const EMPTY:Node=Node {cost:u32::MAX,state:0,reps:[0;4],previous:0,action:Action::Literal};
fn improve(nodes:&mut [Node],from:usize,action:Action,cost:u32) {
    let to=from+action.len();if to>=nodes.len(){return;}
    let total=nodes[from].cost.saturating_add(cost);
    if total<nodes[to].cost {let(state,reps)=action.advance(nodes[from].state,nodes[from].reps);
        nodes[to]=Node {cost:total,state,reps,previous:from,action};}
}
fn match_len(data:&[u8],pos:usize,dist:usize,limit:usize)->usize {
    if dist>=pos {return 0;}let mut len=0;
    while len<limit && data[pos+len]==data[pos+len-dist-1] {len+=1;}
    len
}

pub(super) fn encode_chunk(s:&mut States,rc:&mut RangeEncoder,data:&[u8],table:&MatchTable,
    hybrid:Option<&HashChain>,parameters:Parameters,mut pos:usize,end:usize,cancel:&AtomicBool)->Result<usize,BuildError> {
    // Bounded DP with explicit state and rep histories. Literal -> rep and
    // match -> literal -> rep paths arise naturally as successive graph edges.
    let mut nodes=[EMPTY;WINDOW+1];
    let mut candidates=Vec::with_capacity(274);
    let mut path=Vec::with_capacity(WINDOW);
    let mut normal_prices = [[(0, 0); MAX_MATCH + 1]; 4];
    let mut repeat_prices = [[(0, 0); MAX_MATCH + 1]; 4];
    let mut generation = 0;
    while pos<end && rc.output_len()<CHUNK_TARGET {
        if cancel.load(Ordering::Relaxed) {return Err(BuildError::Cancelled);}
        let main=match_at(data,table,parameters.depth,pos,false);
        let rep=best_rep(data,pos,&s.reps);
        let direct=if rep.len>=parameters.fast_length {Some(Action::Rep{index:rep.dist,len:rep.len})}
            else if main.len>=parameters.fast_length {Some(Action::Normal{dist:main.dist,len:main.len})}else{None};
        if let Some(action)=direct {action.encode(s,rc,data,pos);pos+=action.len();continue;}
        if main.len<2 && rep.len<2 {s.literal_or_rep(rc,data,pos);pos+=1;continue;}
        let horizon=(data.len().min(end+MAX_MATCH)-pos).min(WINDOW);
        generation += 1;
        nodes[0]=Node {cost:0,state:s.state,reps:s.reps,..EMPTY};
        let graph = &mut nodes[..=horizon];
        let mut reached=1usize;let mut endpoint=horizon;
        for cur in 0..horizon {
            if cancel.load(Ordering::Relaxed) {return Err(BuildError::Cancelled);}
            if cur==reached {endpoint=cur;break;}
            let at=pos+cur;let node=graph[cur];let limit=MAX_MATCH.min(horizon-cur);
            let main=match_at(data,table,parameters.depth,at,false);
            if cur>0 && main.len>=parameters.fast_length {endpoint=cur;break;}
            improve(graph,cur,Action::Literal,literal(s,node.state,data,at,node.reps[0]));
            if node.reps[0]<at && data[at]==data[at-node.reps[0]-1] {
                improve(graph,cur,Action::Rep{index:0,len:1},rep_price(s,node.state,at,0,true));
            }
            for index in 0..4 {
                let n=match_len(data,at,node.reps[index],limit);
                if n<2 {continue;}reached=reached.max(cur+n);
                let base=rep_price(s,node.state,at,index,false);
                let (state, reps) = (Action::Rep { index, len: 2 }).advance(node.state, node.reps);
                for (offset, target) in graph[cur+2..=cur+n].iter_mut().enumerate() {
                    let len = offset + 2;
                    let cost = node.cost.saturating_add(base
                        + length_cached(&mut repeat_prices[at & 3], generation, &s.rep_lengths, len, at & 3));
                    if cost < target.cost {
                        *target = Node { cost, state, reps, previous: cur, action: Action::Rep { index, len } };
                    }
                }
            }
            candidates.clear();
            if let Some(chain)=hybrid {chain.candidates(data,at,limit,main,parameters.cycles,&mut candidates);}
            else if main.len>=2 {candidates.push(main);}
            let base=price(s.is_match[node.state][at&3],true)+price(s.is_rep[node.state],false);
            let mut previous_len=1;
            for candidate in &candidates {
                let n=candidate.len.min(limit);reached=reached.max(cur+n);
                if previous_len >= n { continue; }
                let long_distance = if n >= 5 { distance(s, 5, candidate.dist) } else { 0 };
                let dist = candidate.dist;
                let (state, reps) = (Action::Normal { dist, len: 2 }).advance(node.state, node.reps);
                let first_len = previous_len + 1;
                for (offset, target) in graph[cur+first_len..=cur+n].iter_mut().enumerate() {
                    let len = first_len + offset;
                    let distance_price = if len >= 5 { long_distance } else { distance(s, len, dist) };
                    let cost = node.cost.saturating_add(base + distance_price
                        + length_cached(&mut normal_prices[at & 3], generation, &s.lengths, len, at & 3));
                    if cost < target.cost {
                        *target = Node { cost, state, reps, previous: cur, action: Action::Normal { dist, len } };
                    }
                }
                previous_len=previous_len.max(n);
            }
        }
        path.clear();let mut index=endpoint;
        while index>0 {path.push(nodes[index].action);index=nodes[index].previous;}
        // Every edge lands at or before the furthest node reached. Leave
        // untouched nodes empty for the next graph.
        for node in &mut nodes[..=reached] {
            node.cost = u32::MAX;
        }
        for action in path.iter().rev().copied() {action.encode(s,rc,data,pos);pos+=action.len();}
    }
    Ok(pos)
}
