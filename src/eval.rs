//! Scoring a rack against every hand on the card, and every throw from it.
//!
//! A hand's cost adds up its missing tiles, and its weight is `exp(-k * cost)`. A rack's outlook is the
//! sum over every hand, so being near several hands counts for more than being near one.
//!
//! Costs are whole numbers packed next to the tile counts, so one integer addition per block gives a
//! hand's pair tiles missing, group tiles missing and cost together. Only blocks whose tile changed
//! since the last look are worked out again.

use crate::card::{Card, Hand, STRIDE};
use crate::policy::Policy;
use crate::rng::mix;
use crate::tiles::{COPIES, JOKER, KINDS, Rack};

/// Tiles away when no hand is possible.
pub const FAR: u8 = 99;
/// The most different blocks a card can use.
pub const BLOCKS: usize = 1024;
const MASK: usize = BLOCKS - 1;
/// This many cost steps make one unit.
const UNIT: u64 = 65536;
/// Added to every hand so that a bonus for card value can't push a cost below zero.
const BIAS: f32 = 4.0;
/// Costs of this many units and up weigh nothing.
const DEEP: u64 = 32;
const DEAD: u64 = 1 << 40;
const EXACT: u64 = 1 << 60;

fn fixed(x: f32) -> u64 {
    (x * UNIT as f32 + 0.5).max(0.0) as u64
}

/// A policy with its costs worked out in advance.
///
/// A cell packs what one block costs: pair tiles missing in the low byte, group tiles missing in the
/// next, and the cost above that. Adding a hand's cells gives all three at once.
#[derive(Clone)]
pub struct Table {
    pub p: Policy,
    /// Being m short of a pair or single with l copies left: `hard[l * 8 + m]`.
    hard: [u64; 72],
    soft: [u64; 72],
    /// Cost of the m-th missing tile of a group, which is what a joker saves: `each[l * 8 + m]`.
    each: [u64; 72],
    conc: [u64; 16],
    worth: [u64; 256],
    /// exp(-k * cost), split into a coarse and a fine step.
    coarse: [f32; 256],
    fine: [f32; 256],
    /// Hands costing this much more than the best add too little to count, or to follow.
    ignore: u64,
    drop: u64,
    /// Tells tables apart, so a scan knows when its cells are out of date.
    tag: u64,
    /// The same player without defence or search, which is how a searching player imagines everyone.
    pub(crate) plain: Option<Box<Table>>,
}

/// How hard the next copy is to find when `left` copies are unseen: 1 for the last one, less for more.
fn scarce(p: &Policy, left: usize) -> f32 {
    if !p.rough {
        return 1.0 / left as f32;
    }
    match left {
        0 | 1 => 1.0,
        2 => 0.5,
        _ => 0.0,
    }
}

impl Table {
    pub fn new(p: Policy) -> Table {
        let c = p.cost;
        // Worked out in double and then rounded, so that ties break the same way on every machine.
        let exp = |cost: f64| (-p.k as f64 * cost).exp() as f32;
        let mut t = Table {
            hard: [DEAD << 16; 72],
            soft: [0; 72],
            each: [0; 72],
            conc: std::array::from_fn(|i| fixed(c[6] * i as f32)),
            worth: [0; 256],
            coarse: std::array::from_fn(|i| exp(i as f64 / 8.0 - BIAS as f64)),
            fine: std::array::from_fn(|i| exp((i as f64 + 0.5) / 2048.0)),
            ignore: fixed(9.21 / p.k),
            drop: fixed(6.21 / p.k),
            tag: 1,
            plain: (p.worlds > 0).then(|| Box::new(Table::new(Policy { worlds: 0, gamma: 0.0, every: 8, ..p.clone() }))),
            p,
        };
        let p = &t.p;
        for l in 0..9 {
            let mut h = 0.0;
            let mut s = 0;
            t.hard[l * 8] = 0;
            for m in 1..8 {
                if m <= l {
                    h += c[0] + c[1] * scarce(p, l + 1 - m);
                    t.hard[l * 8 + m] = fixed(h) << 16 | m as u64;
                }
                let base = if m <= l {
                    c[2] + c[3] * if p.rough { scarce(p, l + 1 - m) } else { 1.0 / (l + 2 - m) as f32 }
                } else {
                    c[4]
                };
                let e = fixed(base + if m > 1 { c[5] } else { 0.0 });
                t.each[l * 8 + m] = e;
                s += e;
                t.soft[l * 8 + m] = s << 16 | (m as u64) << 8;
            }
        }
        for v in 1..256 {
            let bonus = if p.beta != 0.0 { p.beta * (v as f64 / 25.0).ln() as f32 / p.k } else { 0.0 };
            t.worth[v] = fixed(BIAS - bonus);
        }
        for i in 0..72 {
            t.tag = mix(t.tag ^ t.hard[i]) ^ mix(t.soft[i] + i as u64);
        }
        t.tag ^= t.p.blind as u64;
        t
    }

    /// exp(-k * cost), to within about k / 4096.
    #[inline(always)]
    fn weight(&self, cost: u64) -> f32 {
        if cost >= DEEP * UNIT {
            return 0.0;
        }
        self.coarse[(cost >> 13) as usize & 255] * self.fine[(cost >> 5) as usize & 255]
    }

    /// The cell of block g for someone holding `held` of its tile with `live` copies unseen, and what a
    /// joker saves there.
    #[inline(always)]
    fn cell(&self, c: &Card, g: usize, held: u8, live: u8, done: u8) -> (u64, u64) {
        let n = c.size[g];
        if done >> n & 1 == 1 {
            return (0, 0);
        }
        let m = n.saturating_sub(held.saturating_sub(c.prior[g]));
        let at = live as usize * 8 + m as usize;
        if c.soft[g] { (self.soft[at], self.each[at]) } else { (self.hard[at], 0) }
    }

    /// What two jokers save in one block.
    #[inline(always)]
    fn both(&self, live: u8, cell: u64, lift: u64) -> u64 {
        let m = (cell >> 8 & 255) as usize;
        if m > 1 { lift + self.each[live as usize * 8 + m - 1] } else { lift }
    }

    /// What a hand costs before jokers.
    #[inline(always)]
    fn bare(&self, h: &Hand, raw: u64, jokers: u64) -> u64 {
        let soft = raw >> 8 & 255;
        let shut = if h.concealed { self.conc[soft.saturating_sub(jokers) as usize & 15] } else { 0 };
        (raw >> 16) + self.worth[h.value as usize] + shut
    }
}

/// Bit n of `done[t]` marks an exposed group of n tiles t.
#[inline(always)]
pub fn is_done(done: &Rack, t: usize, n: u8) -> bool {
    done[t] >> n & 1 == 1
}

/// Tiles away: pairs need the real tile, groups can lean on jokers.
#[inline(always)]
fn away(raw: u64, jokers: u64) -> u64 {
    (raw & 255) + (raw >> 8 & 255).saturating_sub(jokers)
}

/// What a block costs, what one joker saves there, and what two save.
#[derive(Clone, Copy, Default)]
struct Cell {
    cost: u64,
    lift: u64,
    pair: u64,
}

/// One rack scored against every hand still possible.
pub struct Scan {
    cell: Box<[Cell; BLOCKS]>,
    /// The same after losing one copy of the block's tile.
    less: Box<[Cell; BLOCKS]>,
    /// What that loss adds to the block's cost; 0 between calls to `throws`.
    rise: Box<[u64; BLOCKS]>,
    held: Rack,
    live: Rack,
    done: Rack,
    tag: u64,
    cost: Vec<u64>,
    raw: Vec<u64>,
    /// The hands that matter, with their weights; the rest add up to almost nothing.
    pub near: Vec<u16>,
    pub near_w: Vec<f32>,
    near_raw: Vec<u64>,
    /// The outlook: the sum of every hand's weight.
    pub total: f32,
    /// Tiles away from the closest hand.
    pub best: u8,
    /// Bit t is set when tile t would complete a hand right now.
    pub waits: u64,
}

impl Scan {
    pub fn new(c: &Card) -> Scan {
        let n = c.hands();
        Scan {
            cell: Box::new([Cell::default(); BLOCKS]),
            less: Box::new([Cell::default(); BLOCKS]),
            rise: Box::new([0; BLOCKS]),
            held: [0; KINDS],
            live: COPIES,
            done: [0; KINDS],
            tag: 0,
            cost: vec![0; n],
            raw: vec![0; n],
            near: Vec::with_capacity(n),
            near_w: Vec::with_capacity(n),
            near_raw: Vec::with_capacity(n),
            total: 0.0,
            best: FAR,
            waits: 0,
        }
    }

    /// Scores `rack` against the hands in `cand`.
    pub fn run(&mut self, c: &Card, tb: &Table, rack: &Rack, live: &Rack, done: &Rack, cand: &[u16]) {
        let stale = self.tag != tb.tag;
        for t in 0..KINDS {
            let l = if tb.p.blind { COPIES[t] } else { live[t] };
            if !stale && rack[t] == self.held[t] && l == self.live[t] && done[t] == self.done[t] {
                continue;
            }
            (self.held[t], self.live[t], self.done[t]) = (rack[t], l, done[t]);
            for &g in &c.by_tile[c.tile_at[t]..c.tile_at[t + 1]] {
                let (cost, lift) = tb.cell(c, g as usize, rack[t], l, done[t]);
                self.cell[g as usize & MASK] = Cell { cost, lift, pair: tb.both(l, cost, lift) };
            }
        }
        self.tag = tb.tag;

        let j = rack[JOKER] as u64;
        // First a floor under every hand's cost, which is exact with one joker or none.
        let (mut low, best) = if j == 0 { self.floor::<false>(c, tb, cand, 0) } else { self.floor::<true>(c, tb, cand, j) };
        self.best = best as u8;
        self.near.clear();
        self.near_w.clear();
        self.near_raw.clear();
        self.total = 0.0;
        if low >= DEAD {
            return;
        }
        if j > 1 {
            // Then the exact cost, for the hands whose floor leaves them in the running.
            let floor = low;
            low = DEAD;
            for round in 0..2 {
                for (i, &h) in cand.iter().enumerate() {
                    let first = self.cost[i] <= floor + UNIT;
                    if first != (round == 0) || self.cost[i] >= low + tb.ignore {
                        continue;
                    }
                    let (h, raw) = (&c.hand[h as usize], self.raw[i]);
                    let save = if raw & 0xff00 > 0 { self.jokers_save(c, tb, h, j, KINDS) } else { 0 };
                    let cost = tb.bare(h, raw, j) - save;
                    // Marked so the second round doesn't take it for a floor again.
                    self.cost[i] = if round == 0 { cost | EXACT } else { cost };
                    low = low.min(cost);
                }
            }
        }
        for (i, &h) in cand.iter().enumerate() {
            let cost = self.cost[i] & (EXACT - 1);
            if cost >= low + tb.ignore {
                continue;
            }
            let w = tb.weight(cost);
            self.total += w;
            if cost < low + tb.drop {
                self.near.push(h);
                self.near_w.push(w);
                self.near_raw.push(self.raw[i]);
            }
        }
        if tb.p.keep > 0 {
            self.keep_best(tb.p.keep);
        }
    }

    /// Fills in every hand's cost with the best single joker's saving counted for each joker, and its
    /// waits. Returns the lowest cost and the fewest tiles away.
    #[inline(always)]
    fn floor<const JOKERS: bool>(&mut self, c: &Card, tb: &Table, cand: &[u16], j: u64) -> (u64, u64) {
        let (mut low, mut best) = (DEAD, FAR as u64);
        self.waits = 0;
        let n = cand.len();
        for ((&h, raw_out), cost_out) in cand.iter().zip(&mut self.raw[..n]).zip(&mut self.cost[..n]) {
            let h = &c.hand[h as usize];
            let (mut raw, mut lift) = (0, 0);
            for &g in h.blocks() {
                let x = &self.cell[g as usize & MASK];
                raw += x.cost;
                if JOKERS {
                    lift = lift.max(x.lift);
                }
            }
            let mut cost = tb.bare(h, raw, j);
            if JOKERS {
                cost = cost.saturating_sub(lift * j);
            }
            *raw_out = raw;
            *cost_out = cost;
            low = low.min(cost);
            // A hand that can't be made costs so much that its counts don't matter.
            let d = if raw >> 16 < DEAD { away(raw, j) } else { FAR as u64 };
            best = best.min(d);
            if d == 1 {
                self.waits |= waits_of(c, &self.cell, h, raw);
            }
        }
        (low, best)
    }

    /// Forgets every hand but the best `n`.
    fn keep_best(&mut self, n: usize) {
        let mut order: Vec<usize> = (0..self.near.len()).collect();
        // Equal hands stay in card order.
        order.sort_by(|&a, &b| self.near_w[b].total_cmp(&self.near_w[a]));
        order.truncate(n);
        self.near = order.iter().map(|&i| self.near[i]).collect();
        self.near_raw = order.iter().map(|&i| self.near_raw[i]).collect();
        self.near_w = order.iter().map(|&i| self.near_w[i]).collect();
        self.total = self.near_w.iter().sum();
    }

    /// The hand in `near` with the most weight, which is then set to 0 so the next call finds the next.
    pub fn take_heaviest(&mut self) -> Option<usize> {
        let mut best = 0;
        for i in 0..self.near_w.len() {
            if self.near_w[i] > self.near_w[best] {
                best = i;
            }
        }
        if self.near_w.is_empty() || self.near_w[best] <= 0.0 {
            return None;
        }
        self.near_w[best] = 0.0;
        Some(self.near[best] as usize)
    }

    /// What several jokers save, each filling the most expensive missing group tile. If `without` is a
    /// tile, one copy of it has just been thrown.
    #[inline(never)]
    fn jokers_save(&self, c: &Card, tb: &Table, h: &Hand, jokers: u64, without: usize) -> u64 {
        let gs = h.blocks();
        if jokers == 2 && without == KINDS {
            // The best of two in one block, or one each in the best two blocks.
            let (mut a, mut b, mut same) = (0, 0, 0);
            for &g in gs {
                let x = &self.cell[g as usize & MASK];
                if x.lift > a {
                    (a, b) = (x.lift, a);
                } else {
                    b = b.max(x.lift);
                }
                same = same.max(x.pair);
            }
            return same.max(a + b);
        }
        let mut at = [0usize; STRIDE];
        let mut n = 0;
        for &g in gs {
            let g = g as usize & MASK;
            let t = c.tile[g] as usize;
            let m = (if t == without { &self.less[g] } else { &self.cell[g] }).cost >> 8 & 255;
            if m > 0 {
                at[n] = self.live[t] as usize * 8 + m as usize;
                n += 1;
            }
        }
        let mut out = 0;
        for _ in 0..jokers {
            let (mut most, mut which) = (0, n);
            for (i, &a) in at[..n].iter().enumerate() {
                if a & 7 > 0 && tb.each[a] > most {
                    (most, which) = (tb.each[a], i);
                }
            }
            if which == n {
                break;
            }
            out += most;
            at[which] -= 1;
        }
        out
    }

    /// A hand's weight with its jokers placed.
    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    fn weight_of(&self, c: &Card, tb: &Table, h: &Hand, raw: u64, lift: u64, jokers: u64, without: usize) -> f32 {
        let mut cost = tb.bare(h, raw, jokers);
        if raw & 0xff00 > 0 && jokers > 0 {
            if cost >= DEEP * UNIT + lift * jokers {
                return 0.0;
            }
            cost -= if jokers == 1 { lift } else { self.jokers_save(c, tb, h, jokers, without) };
        }
        tb.weight(cost)
    }

    /// The outlook after throwing each kind of tile held, or -1 for kinds not held. Call after `run`.
    pub fn throws(&mut self, c: &Card, tb: &Table, rack: &Rack) -> [f32; KINDS] {
        let j = rack[JOKER] as u64;
        let mut out: [f32; KINDS] = std::array::from_fn(|t| if rack[t] > 0 { self.total } else { -1.0 });
        // Blocks as they would be with one copy of their tile gone.
        for t in (0..KINDS).filter(|&t| rack[t] > 0) {
            for &g in &c.by_tile[c.tile_at[t]..c.tile_at[t + 1]] {
                let (cost, lift) = tb.cell(c, g as usize, rack[t] - 1, self.live[t], self.done[t]);
                let g = g as usize & MASK;
                self.less[g] = Cell { cost, lift, pair: tb.both(self.live[t], cost, lift) };
                self.rise[g] = cost - self.cell[g].cost;
            }
        }
        for i in 0..self.near.len() {
            let h = &c.hand[self.near[i] as usize];
            let w = self.near_w[i];
            let whole = self.near_raw[i];
            let gs = h.blocks();
            // The three blocks a joker helps most, and the two that two jokers help most.
            let (mut a1, mut a2, mut a3, mut p1, mut p2) = (0, 0, 0, 0, 0);
            if j > 0 {
                for &g in gs {
                    let x = &self.cell[g as usize & MASK];
                    if x.lift > a1 {
                        (a1, a2, a3) = (x.lift, a1, a2);
                    } else if x.lift > a2 {
                        (a2, a3) = (x.lift, a2);
                    } else {
                        a3 = a3.max(x.lift);
                    }
                    if j != 2 {
                        continue;
                    }
                    if x.pair > p1 {
                        (p1, p2) = (x.pair, p1);
                    } else {
                        p2 = p2.max(x.pair);
                    }
                }
                out[JOKER] += self.weight_of(c, tb, h, whole, a1, j - 1, KINDS) - w;
            }
            let mut seen = 0u64;
            for &g in gs {
                let g = g as usize & MASK;
                let rise = self.rise[g];
                if rise == 0 {
                    continue;
                }
                let t = c.tile[g] as usize;
                if h.twice || j > 2 {
                    // The tile is in two blocks, or there are many jokers: add it all up again.
                    if seen >> t & 1 == 1 {
                        continue;
                    }
                    seen |= 1 << t;
                    let (mut raw, mut lift) = (whole, 0);
                    for &k in gs {
                        let k = k as usize & MASK;
                        if c.tile[k] as usize == t {
                            raw += self.rise[k];
                            lift = lift.max(self.less[k].lift);
                        } else {
                            lift = lift.max(self.cell[k].lift);
                        }
                    }
                    out[t] += self.weight_of(c, tb, h, raw, lift, j, t) - w;
                    continue;
                }
                let mut cost = tb.bare(h, whole + rise, j);
                if j > 0 {
                    let x = self.cell[g].lift;
                    let y = self.less[g].lift;
                    // The best two among the other blocks.
                    let p = if x == a1 { a2 } else { a1 };
                    let q = if x == a1 || x == a2 { a3 } else { a2 };
                    cost -= if j == 1 {
                        p.max(y)
                    } else {
                        let two = p + q + y - p.min(q.min(y));
                        let one = if self.cell[g].pair == p1 { p2 } else { p1 };
                        two.max(one).max(self.less[g].pair)
                    };
                }
                out[t] += tb.weight(cost) - w;
            }
        }
        for t in 0..KINDS {
            if rack[t] > 0 {
                out[t] = out[t].max(0.0);
                c.by_tile[c.tile_at[t]..c.tile_at[t + 1]].iter().for_each(|&g| self.rise[g as usize & MASK] = 0);
            }
        }
        out
    }
}

#[inline(never)]
fn waits_of(c: &Card, cell: &[Cell; BLOCKS], h: &Hand, raw: u64) -> u64 {
    let pair = raw & 255 == 1;
    let missing = |&&g: &&u16| cell[g as usize & MASK].cost & 0xffff > 0 && c.soft[g as usize] != pair;
    h.blocks().iter().filter(missing).fold(0, |w, &g| w | 1 << c.tile[g as usize])
}

/// Tiles still needed for one hand. The simple, slow definition, used by tests and for settling wins.
pub fn distance(c: &Card, h: usize, rack: &Rack, done: &Rack) -> u8 {
    let (mut hard, mut soft) = (0, 0);
    for &g in c.blocks_of(h) {
        let g = g as usize;
        let t = c.tile[g] as usize;
        if is_done(done, t, c.size[g]) {
            continue;
        }
        let m = c.size[g].saturating_sub(rack[t].saturating_sub(c.prior[g]));
        if c.soft[g] { soft += m } else { hard += m }
    }
    hard + soft.saturating_sub(rack[JOKER])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card::{CARD_A, CARD_B};
    use crate::rng::Rng;
    use crate::tiles::{FLOWER, parse_tiles, shuffled, unseen};

    const NONE: Rack = [0; KINDS];

    fn random_rack(r: &mut Rng, n: usize) -> Rack {
        let mut rack = NONE;
        shuffled(r)[..n].iter().for_each(|&t| rack[t as usize] += 1);
        rack
    }

    #[test]
    fn the_fast_scan_agrees_with_the_slow_definition_of_distance() {
        let c = Card::read(CARD_A).unwrap();
        let tb = Table::new(Policy::default());
        let mut s = Scan::new(&c);
        let mut r = Rng::new(7);
        for _ in 0..200 {
            let rack = random_rack(&mut r, 13);
            s.run(&c, &tb, &rack, &unseen(&rack, &NONE), &NONE, &c.all);
            assert_eq!(s.best, (0..c.hands()).map(|h| distance(&c, h, &rack, &NONE)).min().unwrap());
        }
    }

    #[test]
    fn the_outlook_after_a_throw_matches_scoring_the_smaller_rack() {
        let c = Card::read(CARD_A).unwrap();
        let tb = Table::new(Policy::default());
        let (mut s, mut again) = (Scan::new(&c), Scan::new(&c));
        let mut r = Rng::new(11);
        for _ in 0..60 {
            let rack = random_rack(&mut r, 14);
            let live = unseen(&rack, &NONE);
            s.run(&c, &tb, &rack, &live, &NONE, &c.all);
            let out = s.throws(&c, &tb, &rack);
            for t in 0..KINDS {
                if rack[t] == 0 {
                    assert!(out[t] < 0.0);
                    continue;
                }
                let mut less = rack;
                less[t] -= 1;
                again.run(&c, &tb, &less, &live, &NONE, &c.all);
                assert!((again.total - out[t]).abs() <= 0.03 * again.total + 0.0001);
            }
        }
    }

    #[test]
    fn throws_are_exact_with_any_number_of_jokers() {
        let c = Card::read(CARD_B).unwrap();
        let tb = Table::new(Policy::expert());
        let (mut s, mut again) = (Scan::new(&c), Scan::new(&c));
        let mut r = Rng::new(23);
        for round in 0..80 {
            let jokers = round % 5;
            let mut rack = NONE;
            shuffled(&mut r).iter().filter(|&&t| t as usize != JOKER).take(14 - jokers).for_each(|&t| rack[t as usize] += 1);
            rack[JOKER] = jokers as u8;
            let live = unseen(&rack, &NONE);
            s.run(&c, &tb, &rack, &live, &NONE, &c.all);
            // Only the hands within reach are followed, so compare against exactly those.
            let near = s.near.clone();
            s.run(&c, &tb, &rack, &live, &NONE, &near);
            let out = s.throws(&c, &tb, &rack);
            for t in (0..KINDS).filter(|&t| rack[t] > 0) {
                let mut less = rack;
                less[t] -= 1;
                let mut slow = 0.0;
                for &h in &near {
                    again.run(&c, &tb, &less, &live, &NONE, &[h]);
                    slow += again.total;
                }
                assert!((slow - out[t]).abs() <= 0.002 * s.total + 0.0000001);
            }
        }
    }

    #[test]
    fn waits_are_exactly_the_tiles_that_finish_a_hand() {
        let c = Card::read("25 - FF 222d 444d 666b 888b").unwrap();
        let tb = Table::new(Policy::default());
        let mut s = Scan::new(&c);
        let rack = parse_tiles("F F 2d 2d 2d 4d 4d 4d 6b 6b J 8b 8b").unwrap();
        s.run(&c, &tb, &rack, &unseen(&rack, &NONE), &NONE, &c.all);
        // One joker covers either group, so the other group's tile finishes it.
        assert_eq!((s.best, s.waits), (1, 1 << 14 | 1 << 16));
        let pair = parse_tiles("F 2d 2d 2d 4d 4d 4d 6b 6b 6b 8b 8b 8b").unwrap();
        s.run(&c, &tb, &pair, &unseen(&pair, &NONE), &NONE, &c.all);
        assert_eq!((s.best, s.waits), (1, 1 << FLOWER));
    }

    #[test]
    fn keeping_a_few_hands_sums_exactly_the_heaviest_ones() {
        let c = Card::read(CARD_A).unwrap();
        let all = Table::new(Policy::default());
        let few = Table::new(Policy { keep: 3, ..Policy::default() });
        let (mut s, mut k) = (Scan::new(&c), Scan::new(&c));
        let mut r = Rng::new(3);
        for _ in 0..60 {
            let rack = random_rack(&mut r, 14);
            let live = unseen(&rack, &NONE);
            s.run(&c, &all, &rack, &live, &NONE, &c.all);
            k.run(&c, &few, &rack, &live, &NONE, &c.all);
            let mut w = s.near_w.clone();
            w.sort_by(|a, b| b.total_cmp(a));
            let want: f32 = w.iter().take(3).sum();
            assert!(k.near.len() <= 3 && (k.total - want).abs() <= 0.01 * want);
        }
    }
}
