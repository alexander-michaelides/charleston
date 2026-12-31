//! Plays whole games: the Charleston, turns, calls, joker swaps and payments.

use crate::card::Card;
use crate::eval::{FAR, Scan, Table, distance, is_done};
use crate::luck;
use crate::outside::{Pass, Program, View};
use crate::policy::Policy;
use crate::rng::Rng;
use crate::search::{self, Dream};
use crate::tiles::{COPIES, JOKER, KINDS, Rack, TILES, shuffled, unseen};

const NOTHING: Rack = [0; KINDS];
/// Wall tiles gone once everyone has their first hand.
const DEALT: usize = 53;

/// An exposed group: n tiles t, of which `jokers` are jokers.
#[derive(Clone, Copy)]
pub struct Meld {
    pub t: usize,
    pub n: u8,
    pub jokers: u8,
}

pub struct Player {
    pub rack: Rack,
    pub melds: Vec<Meld>,
    /// Bit n of `done[t]` marks an exposed group of n tiles t.
    pub(crate) done: Rack,
    /// Hands still possible given what is exposed.
    pub(crate) cand: Vec<u16>,
    pub(crate) turn: u32,
    pub(crate) best: u8,
    pub(crate) waits: u64,
    /// Hands within reach at the last full look, and how many looks ago that was.
    short: Vec<u16>,
    pub(crate) age: u32,
    /// Bit t is set when some hand within reach could use an exposed group of tile t.
    wants: u64,
    scan: Scan,
    /// The hand a sticky player has settled on.
    goal: Option<u16>,
}

impl Player {
    pub(crate) fn new(c: &Card) -> Player {
        Player {
            rack: NOTHING,
            melds: Vec::new(),
            done: NOTHING,
            cand: c.all.clone(),
            turn: 0,
            best: FAR,
            waits: 0,
            short: Vec::with_capacity(c.hands()),
            age: FAR as u32,
            wants: 0,
            scan: Scan::new(c),
            goal: None,
        }
    }

    fn reset(&mut self, c: &Card) {
        self.rack = NOTHING;
        self.melds.clear();
        self.done = NOTHING;
        self.cand.clone_from(&c.all);
        self.turn = 0;
        self.best = FAR;
        self.waits = 0;
        self.age = FAR as u32;
        self.goal = None;
    }

    /// Copies everything about a player except its scorer, which catches up by itself.
    pub(crate) fn copy_from(&mut self, q: &Player) {
        self.rack = q.rack;
        self.melds.clone_from(&q.melds);
        self.done = q.done;
        self.cand.clone_from(&q.cand);
        self.turn = q.turn;
        self.best = q.best;
        self.waits = q.waits;
        self.short.clone_from(&q.short);
        self.age = q.age;
        self.wants = q.wants;
        self.goal = None;
    }

    /// Scores the rack. Every hand is reconsidered on every few looks; in between, only those within reach.
    pub(crate) fn look(&mut self, c: &Card, tb: &Table, live: &Rack) {
        if self.age < tb.p.every - 1 && self.best > 1 && !self.short.is_empty() {
            self.age += 1;
            self.scan.run(c, tb, &self.rack, live, &self.done, &self.short);
        } else {
            self.scan.run(c, tb, &self.rack, live, &self.done, &self.cand);
            self.short.clone_from(&self.scan.near);
            self.wants = self.short.iter().fold(0, |w, &h| w | c.calls[h as usize]);
            self.age = 0;
        }
        self.best = self.scan.best;
        self.waits = self.scan.waits;
    }

    /// The outlook after each throw, looking only at the hand a stubborn player has settled on if there is one.
    pub(crate) fn throws(&mut self, c: &Card, tb: &Table, live: &Rack) -> [f32; KINDS] {
        if let Some(h) = &self.goal {
            self.scan.run(c, tb, &self.rack, live, &self.done, std::slice::from_ref(h));
        }
        self.scan.throws(c, tb, &self.rack)
    }

    /// Tiles away from the closest hand still possible.
    fn nearest(&self, c: &Card, rack: &Rack) -> u8 {
        self.cand.iter().map(|&h| distance(c, h as usize, rack, &self.done)).min().unwrap_or(FAR)
    }

    /// The best hand this rack completes, as card points (doubled if jokerless), or 0.
    fn win_value(&self, c: &Card, rack: &Rack) -> i64 {
        let clean = rack[JOKER] == 0 && self.melds.iter().all(|m| m.jokers == 0);
        let won = self.cand.iter().map(|&h| h as usize).filter(|&h| distance(c, h, rack, &self.done) == 0);
        won.map(|h| c.hand[h].value as i64 * if clean && !c.pairs[h] { 2 } else { 1 }).max().unwrap_or(0)
    }
}

/// How one game ended.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Outcome {
    pub winner: Option<usize>,
    /// Who threw the winning tile, if it was thrown.
    pub thrower: Option<usize>,
    /// Points on the card, doubled if jokerless.
    pub value: i64,
    pub draws: usize,
    pub net: [i64; 4],
}

impl Outcome {
    /// Who pays what: the thrower pays double and the others single, or everyone pays double on a self-pick.
    fn new(winner: Option<usize>, thrower: Option<usize>, value: i64, draws: usize) -> Outcome {
        let mut net = [0; 4];
        if let Some(w) = winner {
            for q in (0..4).filter(|&q| q != w) {
                net[q] = if thrower.is_none_or(|t| t == q) { -2 * value } else { -value };
                net[w] -= net[q];
            }
        }
        Outcome { winner, thrower, value, draws, net }
    }
}

/// What a game was like along the way, for studying strategy.
#[derive(Default)]
pub struct Log {
    pub turns: Vec<TurnNote>,
    pub throws: Vec<ThrowNote>,
    /// Tiles away and jokers held after the deal and after each pass: `[seat][step]`.
    pub pass_d: [[u8; 7]; 4],
    pub pass_j: [[u8; 7]; 4],
}

pub struct TurnNote {
    pub seat: usize,
    pub turn: u32,
    /// Tiles away after the throw.
    pub away: u8,
    pub outlook: f32,
    pub wall: usize,
}

pub struct ThrowNote {
    pub seat: usize,
    pub turn: u32,
    pub tile: usize,
    /// Copies the thrower could already see, not counting this one.
    pub seen: u8,
    /// The most groups any opponent had exposed.
    pub melds: usize,
    /// Someone won with it.
    pub hit: bool,
}

/// Buffers reused from game to game, so a game allocates next to nothing.
pub struct Desk {
    /// The card it was made for.
    card: u64,
    pub p: Vec<Player>,
    /// Each seat's luck with the draw in the last game, if `measure` is on.
    pub luck: [f64; 4],
    pub measure: bool,
    /// Inside an imagined game nobody searches.
    pub(crate) imagining: bool,
    /// For playing out imagined games; made when first needed.
    pub(crate) dream: Option<Box<Dream>>,
    scan: Scan,
    pool: Vec<u16>,
    /// What each seat needs going by its exposures, and `seen[me][q]` as seat `me` sees it.
    guess: [Guess; 4],
    seen: [[Guess; 4]; 4],
    /// Other people's bots, started when first needed, and the passes they are told about.
    programs: Vec<Program>,
    passes: [Vec<Pass>; 4],
}

impl Desk {
    pub fn new(c: &Card) -> Desk {
        Desk {
            card: c.id,
            p: (0..4).map(|_| Player::new(c)).collect(),
            luck: [0.0; 4],
            measure: false,
            imagining: false,
            dream: None,
            scan: Scan::new(c),
            pool: Vec::with_capacity(c.hands()),
            guess: [Guess::STALE; 4],
            seen: [[Guess::STALE; 4]; 4],
            programs: Vec::new(),
            passes: Default::default(),
        }
    }

    /// Puts a question to the program playing `seat`.
    fn ask<T>(
        &mut self,
        c: &Card,
        tb: &Table,
        seat: usize,
        table: &Rack,
        wall: usize,
        f: impl FnOnce(&mut Program, &View) -> T,
    ) -> T {
        let command = tb.p.program.as_ref().expect("only asked of seats another program plays");
        let i = self.programs.iter().position(|x| x.command == *command).unwrap_or_else(|| {
            self.programs.push(Program::start(command, c));
            self.programs.len() - 1
        });
        f(&mut self.programs[i], &View { p: &self.p, seat, passes: &self.passes[seat], table, wall })
    }
}

/// Where a game stands, apart from what the players hold.
#[derive(Clone, Copy)]
pub(crate) struct Board {
    pub wall: [u8; TILES],
    pub at: usize,
    /// Tiles everyone can see: thrown or exposed.
    pub table: Rack,
    pub me: usize,
    pub draw: bool,
    /// Pause before the draw from this place in the wall.
    pub stop: usize,
}

/// A throw waiting for answers, from the seat `first` places after the thrower on.
#[derive(Clone, Copy)]
pub(crate) struct Thrown {
    pub t: usize,
    pub first: usize,
}

/// How often a player with e exposures is one tile from winning, by turn number in fours. Measured from games.
const READY: [[f32; 6]; 5] = [
    [0.001, 0.006, 0.019, 0.04, 0.076, 0.14],
    [0.02, 0.066, 0.136, 0.19, 0.262, 0.33],
    [0.15, 0.242, 0.332, 0.427, 0.492, 0.5],
    [0.33, 0.37, 0.6, 0.6, 0.66, 0.7],
    [1.0; 6],
];

/// What a player is likely to need, taking every hand their exposures allow as equally likely.
#[derive(Clone, Copy)]
struct Guess {
    /// The exposures and used-up tiles this was worked out for.
    done: Rack,
    gone: u64,
    /// How much of what is missing is each tile, and the hands' points, both added up over `hands`.
    share: [f32; KINDS],
    points: f32,
    hands: f32,
}

impl Guess {
    /// Nobody has every group exposed, so this never matches and is worked out on first use.
    const STALE: Guess = Guess { done: [255; KINDS], gone: 0, share: [0.0; KINDS], points: 0.0, hands: 0.0 };

    /// Counts hand h `w` times.
    fn count(&mut self, c: &Card, p: &Player, h: usize, w: f32) {
        // Pairs can't be called, so they take longer to fill.
        let missing = || {
            let all = c.blocks_of(h).iter().map(|&g| g as usize);
            let left = all.filter(|&g| !is_done(&p.done, c.tile[g] as usize, c.size[g]));
            left.map(|g| (c.tile[g] as usize, if c.soft[g] { 1.0 } else { 1.6 }))
        };
        let open: f32 = missing().map(|x| x.1).sum();
        if open > 0.0 {
            missing().for_each(|(t, x)| self.share[t] += w * x / open);
            self.hands += w;
            self.points += w * c.hand[h].value as f32;
        }
    }

    fn of(c: &Card, p: &Player) -> Guess {
        let mut out = Guess { done: p.done, ..Guess::STALE };
        p.cand.iter().for_each(|&h| out.count(c, p, h as usize, 1.0));
        out
    }

    /// The same when some tiles are gone: hands that need a pair of them become unlikely.
    fn without(mut self, c: &Card, p: &Player, gone: u64) -> Guess {
        self.gone = gone;
        for h in p.cand.iter().map(|&h| h as usize).filter(|&h| c.needs_pair[h] & gone != 0) {
            let lost = (c.needs_pair[h] & gone).count_ones();
            self.count(c, p, h, 0.1f32.powi(lost as i32) - 1.0);
        }
        self
    }
}

/// Chance that each tile, thrown now, lets someone win, and the card points that would cost.
struct Risk {
    p: [f32; KINDS],
    points: [f32; KINDS],
}

fn risk(c: &Card, d: &mut Desk, me: usize, live: &Rack) -> Risk {
    let mut out = Risk { p: [0.0; KINDS], points: [0.0; KINDS] };
    let gone = (0..KINDS).filter(|&t| live[t] == 0).fold(0, |m, t| m | 1 << t);
    for (q, p) in d.p.iter().enumerate() {
        let ready = READY[p.melds.len().min(4)][(p.turn as usize / 4).min(5)];
        if q == me || ready < 0.01 {
            continue;
        }
        // Both change rarely: the first with an exposure, the second when a tile runs out too.
        let (all, seen) = (&mut d.guess[q], &mut d.seen[me][q]);
        if all.done != p.done {
            *all = Guess::of(c, p);
        }
        if (seen.done, seen.gone) != (p.done, gone) {
            *seen = all.without(c, p, gone);
        }
        if seen.hands <= 0.0 {
            continue;
        }
        for t in 0..KINDS {
            let x = ready * seen.share[t].max(0.0) / seen.hands * (live[t] + 1) as f32 / COPIES[t] as f32;
            out.p[t] += x;
            out.points[t] += x * seen.points / seen.hands;
        }
    }
    for t in 0..KINDS {
        if out.p[t] > 0.0 {
            out.points[t] /= out.p[t];
            out.p[t] = (2.2 * out.p[t]).min(0.15 + 0.75 * out.p[t]).min(1.0);
        }
    }
    out
}

/// Chance of winning from an outlook `u` with `wall` tiles left.
pub fn win_odds(p: &Policy, u: f32, wall: usize) -> f32 {
    let x = (u as f64 + 1e-12).ln() * 1.6 / p.k as f64;
    let w = wall as f64;
    let l = (w + 1.0).ln();
    let f = p.fit.map(|f| f as f64);
    (1.0 / (1.0 + (-(f[0] + f[1] * x + f[2] * w + f[3] * x * w + f[4] * l + f[5] * x * l)).exp())) as f32
}

/// The highest score among tiles held; tiles not held score -1.
pub(crate) fn top_of(v: &[f32; KINDS]) -> Option<usize> {
    let mut best = None;
    let mut high = -0.5;
    for (t, &x) in v.iter().enumerate() {
        if x > high {
            (high, best) = (x, Some(t));
        }
    }
    best
}

fn random_held(rack: &Rack, r: &mut Rng) -> usize {
    let held = || (0..KINDS).filter(|&t| rack[t] > 0);
    held().nth(r.below(held().count())).unwrap()
}

/// Three tiles to pass, never a joker.
fn pass_three(c: &Card, tb: &Table, d: &mut Desk, seat: usize, over: usize, r: &mut Rng) -> [usize; 3] {
    if tb.p.program.is_some() {
        return d.ask(c, tb, seat, &NOTHING, TILES - DEALT, |x, v| x.pass(v, over));
    }
    let mut rack = d.p[seat].rack;
    let live = unseen(&rack, &NOTHING);
    std::array::from_fn(|i| {
        // The first look finds the hands within reach; the next two only need those.
        let scan = &mut d.p[seat].scan;
        scan.run(c, tb, &rack, &live, &NOTHING, if i == 0 { &c.all } else { &d.pool });
        if i == 0 {
            d.pool.clone_from(&scan.near);
        }
        let mut u = scan.throws(c, tb, &rack);
        u[JOKER] = -1.0;
        let mut t = top_of(&u).expect("a rack can't be all jokers");
        if tb.p.noise > 0.0 && r.unit() < tb.p.noise {
            let mut naturals = rack;
            naturals[JOKER] = 0;
            t = random_held(&naturals, r);
        }
        rack[t] -= 1;
        t
    })
}

/// Settles a stubborn player on one hand, unless it already has one that can still be made.
fn settle(c: &Card, tb: &Table, d: &mut Desk, seat: usize, live: &Rack, r: &mut Rng) {
    let (p, scan) = (&mut d.p[seat], &mut d.scan);
    if let Some(h) = p.goal {
        let h = h as usize;
        let fits = p.melds.iter().all(|m| c.has(h, m.t, m.n));
        // Even a stubborn player gives up once a needed pair is visibly gone.
        let alive = c.blocks_of(h).iter().map(|&g| g as usize).all(|g| {
            let t = c.tile[g] as usize;
            c.soft[g] || p.rack[t] + live[t] >= c.size[g] + c.prior[g]
        });
        if fits && alive {
            return;
        }
    }
    p.goal = None;
    scan.run(c, tb, &p.rack, live, &p.done, &p.cand);
    if scan.near.is_empty() {
        return;
    }
    // One of the four closest, at random.
    let mut got = scan.near[0];
    for _ in 0..=r.below(4) {
        match scan.take_heaviest() {
            Some(h) => got = h as u16,
            None => break,
        }
    }
    p.goal = Some(got);
}

/// Which tile to throw. The scan and `u` must be fresh for this 14-tile rack.
pub(crate) fn choose(c: &Card, tb: &Table, d: &mut Desk, b: &Board, u: &[f32; KINDS], live: &Rack, r: &mut Rng) -> usize {
    let p = &tb.p;
    let me = b.me;
    let wall = TILES - b.at;
    if p.program.is_some() {
        return d.ask(c, tb, me, &b.table, wall, |x, v| x.throw(v));
    }
    let mut t = top_of(u).expect("someone about to throw holds tiles");
    if p.noise > 0.0 && r.unit() < p.noise {
        return random_held(&d.p[me].rack, r);
    }
    if p.rollouts > 0 {
        t = by_rollouts(c, tb, d, me, u, live, wall, r);
    }
    if p.gamma > 0.0 {
        // Points you expect to win, minus points this throw risks. A winning tile costs the thrower
        // double, but everyone else pays too, so the true price is one extra share plus your own chances.
        let k = risk(c, d, me, live);
        let mut worth = [f32::MIN; KINDS];
        let mut best = f32::MIN;
        for x in (0..KINDS).filter(|&x| u[x] >= 0.0) {
            let hope = win_odds(p, u[x], wall) * 156.0;
            worth[x] = hope - p.gamma * k.p[x] * (2.0 * k.points[x] - 36.0 + hope);
            if worth[x] > best {
                (best, t) = (worth[x], x);
            }
        }
        return if p.worlds > 0 && !d.imagining { search::throw(c, tb, d, b, &worth, t, live, r) } else { t };
    }
    if p.tie > 0.0 || p.defend > 0 { safest(c, tb, d, me, u, t, live) } else { t }
}

/// Simple defence: `t`, or a safer tile when folding (`defend`) or when nearly as good (`tie`).
fn safest(c: &Card, tb: &Table, d: &mut Desk, me: usize, u: &[f32; KINDS], mut t: usize, live: &Rack) -> usize {
    let p = &tb.p;
    let mut less = d.p[me].rack;
    less[t] -= 1;
    d.scan.run(c, tb, &less, live, &d.p[me].done, &d.p[me].cand);
    let mut could = [0.0f32; KINDS];
    let mut most = 0;
    for (q, foe) in d.p.iter().enumerate() {
        let e = foe.melds.len();
        if q == me || e < if p.defend > 0 { 2 } else { 1 } {
            continue;
        }
        most = most.max(e);
        let n = foe.cand.len().max(1) as f32;
        for &h in &foe.cand {
            for &g in c.blocks_of(h as usize) {
                let x = c.tile[g as usize] as usize;
                if !is_done(&foe.done, x, c.size[g as usize]) {
                    could[x] += 1.0 / n;
                }
            }
        }
    }
    let fold = p.defend > 0 && most >= 2 && d.scan.best >= p.defend;
    if fold || p.tie > 0.0 {
        let floor = if fold { -0.5 } else { u[t] * p.tie };
        let mut low = f32::MAX;
        for x in (0..KINDS).filter(|&x| x != JOKER && u[x] >= 0.0 && u[x] >= floor) {
            let v = if fold {
                could[x] * (live[x] + 1) as f32
            } else {
                live[x] as f32 / COPIES[x] as f32 + if could[x] > 0.0 { 10.0 } else { 0.0 }
            };
            if v < low {
                (low, t) = (v, x);
            }
        }
    }
    t
}

/// The calculator: plays out many futures for each of its four best throws.
#[allow(clippy::too_many_arguments)]
fn by_rollouts(c: &Card, tb: &Table, d: &mut Desk, me: usize, u: &[f32; KINDS], live: &Rack, wall: usize, r: &mut Rng) -> usize {
    let p = &d.p[me];
    let mut left = *u;
    let mut pick = top_of(u).unwrap_or(JOKER);
    let mut best = -1.0;
    let turns = wall.div_ceil(4).min(10);
    for _ in 0..4 {
        let Some(t) = top_of(&left) else { break };
        left[t] = -1.0;
        let mut less = p.rack;
        less[t] -= 1;
        d.scan.run(c, tb, &less, live, &p.done, &p.cand);
        let mut v = 0.0f32;
        for _ in 0..3 {
            let Some(h) = d.scan.take_heaviest() else { break };
            let x = finish_odds(c, h, &less, &p.done, live, turns, tb.p.rollouts, r) * c.hand[h].value as f32;
            v = v.max(x) + 0.3 * v.min(x);
        }
        if v > best {
            (best, pick) = (v, t);
        }
    }
    pick
}

/// Chance of finishing one hand within `turns` if nobody else wins first. Each turn you draw an
/// unseen tile, then three opponents each throw a random unseen natural.
#[allow(clippy::too_many_arguments)]
fn finish_odds(c: &Card, h: usize, rack: &Rack, done: &Rack, live: &Rack, turns: usize, runs: usize, r: &mut Rng) -> f32 {
    let mut pool: Vec<u8> = Vec::with_capacity(TILES);
    for (t, &n) in live.iter().enumerate() {
        pool.extend((0..n).map(|_| t as u8));
    }
    let gs = c.blocks_of(h);
    let mut need = [0u8; crate::card::STRIDE];
    for (n, &g) in need.iter_mut().zip(gs) {
        let g = g as usize;
        let t = c.tile[g] as usize;
        if !is_done(done, t, c.size[g]) {
            *n = c.size[g].saturating_sub(rack[t].saturating_sub(c.prior[g]));
        }
    }
    let short = |n: &[u8], jokers: u8| {
        let (mut hard, mut soft) = (0, 0);
        for (&g, &m) in gs.iter().zip(n) {
            if c.soft[g as usize] { soft += m } else { hard += m }
        }
        hard + soft.saturating_sub(jokers)
    };
    let mut wins = 0;
    for _ in 0..runs {
        let (mut n, mut j, mut left) = (need, rack[JOKER], pool.len());
        let mut won = short(&n, j) == 0;
        for _ in 0..turns {
            if won || left < 4 {
                break;
            }
            for seat in 0..4 {
                let k = r.below(left);
                left -= 1;
                pool.swap(k, left);
                let t = pool[left];
                if t as usize == JOKER {
                    if seat == 0 {
                        j += 1;
                    }
                } else if let Some(i) = (0..gs.len()).find(|&i| n[i] > 0 && c.tile[gs[i] as usize] == t) {
                    let mut last = n;
                    last[i] -= 1;
                    if seat == 0 || short(&last, j) == 0 {
                        n = last;
                    } else if !c.hand[h].concealed && c.soft[gs[i] as usize] && n[i] - 1 <= j {
                        j -= n[i] - 1;
                        n[i] = 0;
                    }
                }
                if short(&n, j) == 0 {
                    won = true;
                    break;
                }
            }
        }
        wins += won as usize;
    }
    wins as f32 / runs as f32
}

fn note_pass(c: &Card, d: &mut Desk, log: &mut Log, tb: [&Table; 4], step: usize) {
    for (i, (p, tb)) in d.p.iter().zip(tb).enumerate() {
        d.scan.run(c, tb, &p.rack, &unseen(&p.rack, &NOTHING), &NOTHING, &c.all);
        log.pass_d[i][step] = d.scan.best;
        log.pass_j[i][step] = p.rack[JOKER];
    }
}

/// Plays one whole game. The seed fixes the wall; `tb[i]` is how seat i plays.
pub fn play(c: &Card, tb: [&Table; 4], d: &mut Desk, seed: u64, dealer: usize, mut log: Option<&mut Log>) -> Outcome {
    assert_eq!(d.card, c.id, "a desk only works with the card it was made for");
    let wall = shuffled(&mut Rng::new(seed));
    // Mistakes and rollouts use their own stream, so every player meets the same wall.
    let mut r = Rng::new(seed ^ 0x5bd1e995);
    d.luck = [0.0; 4];
    let mut at = 0;
    for (i, p) in d.p.iter_mut().enumerate() {
        p.reset(c);
        let n = if i == dealer { 14 } else { 13 };
        wall[at..at + n].iter().for_each(|&t| p.rack[t as usize] += 1);
        at += n;
    }
    for i in (0..4).filter(|&i| tb[i].p.program.is_some()) {
        d.passes[i].clear();
        d.ask(c, tb[i], i, &NOTHING, TILES - DEALT, |x, v| x.deal(v));
    }
    if let Some(log) = log.as_deref_mut() {
        log.turns.clear();
        log.throws.clear();
        note_pass(c, d, log, tb, 0);
    }
    // Right, across, left; then left, across, right unless someone stops it.
    for (step, over) in [1, 2, 3, 3, 2, 1].into_iter().enumerate() {
        if step == 3 {
            let stop = (0..4).any(|i| {
                if tb[i].p.program.is_some() {
                    return d.ask(c, tb[i], i, &NOTHING, TILES - DEALT, |x, v| x.stop(v));
                }
                let p = &mut d.p[i];
                tb[i].p.stop_at > 0 && {
                    p.scan.run(c, tb[i], &p.rack, &unseen(&p.rack, &NOTHING), &NOTHING, &c.all);
                    p.scan.best <= tb[i].p.stop_at
                }
            });
            if stop {
                // Nothing more happens, so the later steps look just like this one.
                if let Some(log) = log.as_deref_mut() {
                    for x in log.pass_d.iter_mut().chain(&mut log.pass_j) {
                        let last = x[3];
                        x[4..].fill(last);
                    }
                }
                break;
            }
        }
        let out: [[usize; 3]; 4] = std::array::from_fn(|i| pass_three(c, tb[i], d, i, over, &mut r));
        for (i, tiles) in out.iter().enumerate() {
            for &t in tiles {
                d.p[i].rack[t] -= 1;
                d.p[(i + over) % 4].rack[t] += 1;
            }
        }
        for i in (0..4).filter(|&i| tb[i].p.program.is_some()) {
            d.passes[i].push(Pass { over, sent: out[i], got: out[(i + 4 - over) % 4] });
        }
        if let Some(log) = log.as_deref_mut() {
            note_pass(c, d, log, tb, step + 1);
        }
    }
    for (p, tb) in d.p.iter_mut().zip(tb) {
        let live = unseen(&p.rack, &NOTHING);
        p.look(c, tb, &live);
    }
    let mut b = Board { wall, at, table: NOTHING, me: dealer, draw: false, stop: usize::MAX };
    play_on(c, tb, d, &mut b, None, &mut r, log).expect("only imagined games pause")
}

/// Plays a game to its end from wherever it stands, or until `b.stop`, which gives `None`.
pub(crate) fn play_on(
    c: &Card,
    tb: [&Table; 4],
    d: &mut Desk,
    b: &mut Board,
    mut from: Option<Thrown>,
    r: &mut Rng,
    mut log: Option<&mut Log>,
) -> Option<Outcome> {
    loop {
        let me = b.me;
        let Thrown { t, first } = match from.take() {
            Some(x) => x,
            None => {
                if b.draw {
                    if b.at >= TILES {
                        return Some(Outcome::new(None, None, 0, b.at - DEALT));
                    }
                    if b.at >= b.stop {
                        return None;
                    }
                    if d.measure {
                        let luck = luck::of_draw(c, tb, d, b);
                        (0..4).for_each(|q| d.luck[q] += luck[q]);
                    }
                    d.p[me].rack[b.wall[b.at] as usize] += 1;
                    b.at += 1;
                }
                d.p[me].turn += 1;
                if tb[me].p.program.is_some() {
                    if d.p.iter().any(|q| q.melds.iter().any(|m| m.jokers > 0 && d.p[me].rack[m.t] > 0)) {
                        let most = d.ask(c, tb[me], me, &b.table, TILES - b.at, |x, v| x.swap(v));
                        swap_jokers(c, &mut d.p, me, &mut b.table, false, most);
                    }
                } else if tb[me].p.swap > 0 {
                    swap_jokers(c, &mut d.p, me, &mut b.table, tb[me].p.swap == 2, COPIES);
                }
                let live = unseen(&d.p[me].rack, &b.table);
                d.p[me].look(c, tb[me], &live);
                if d.p[me].best == 0 {
                    let v = d.p[me].win_value(c, &d.p[me].rack);
                    if v > 0 {
                        return Some(Outcome::new(Some(me), None, v, b.at - DEALT));
                    }
                }
                if tb[me].p.sticky {
                    settle(c, tb[me], d, me, &live, r);
                }
                let u = d.p[me].throws(c, tb[me], &live);
                let t = choose(c, tb[me], d, b, &u, &live, r);
                let p = &mut d.p[me];
                p.rack[t] -= 1;
                b.table[t] += 1;
                // Throwing never brings you closer, so two or more away before means no waits after.
                if p.best < 2 {
                    p.look(c, tb[me], &live)
                } else {
                    p.waits = 0
                }
                if let Some(log) = log.as_deref_mut() {
                    let p = &d.p[me];
                    let away = if p.best < 2 { p.best } else { p.nearest(c, &p.rack) };
                    let melds = (0..4).filter(|&q| q != me).map(|q| d.p[q].melds.len()).max().unwrap_or(0);
                    log.turns.push(TurnNote { seat: me, turn: p.turn, away, outlook: u[t], wall: TILES - b.at });
                    let seen = COPIES[t] - live[t] - 1;
                    log.throws.push(ThrowNote { seat: me, turn: p.turn, tile: t, seen, melds, hit: false });
                }
                Thrown { t, first: 1 }
            }
        };
        let mut next = None;
        if t != JOKER {
            for q in (1..4).map(|k| (me + k) % 4).filter(|_| first == 1) {
                if d.p[q].waits >> t & 1 == 0 {
                    continue;
                }
                let mut full = d.p[q].rack;
                full[t] += 1;
                let v = d.p[q].win_value(c, &full);
                if v > 0 {
                    if let Some(last) = log.as_deref_mut().and_then(|l| l.throws.last_mut()) {
                        last.hit = true;
                    }
                    return Some(Outcome::new(Some(q), Some(me), v, b.at - DEALT));
                }
            }
            for k in first..4 {
                let q = (me + k) % 4;
                let p = &d.p[q];
                if p.rack[t] + p.rack[JOKER] < 2 {
                    continue;
                }
                let n = if tb[q].p.program.is_some() {
                    d.ask(c, tb[q], q, &b.table, TILES - b.at, |x, v| x.call(v, t))
                } else if p.wants >> t & 1 == 1 {
                    let (n, gain) = best_call(c, tb[q], d, q, t, &b.table, r);
                    let yes = n > 0
                        && if tb[q].p.worlds > 0 && !d.imagining {
                            search::call(c, tb[q], d, b, q, Thrown { t, first: k }, n, gain, r)
                        } else {
                            gain >= tb[q].p.margin
                        };
                    if yes { n } else { 0 }
                } else {
                    0
                };
                if n > 0 {
                    expose(c, &mut d.p[q], t, n, &mut b.table);
                    next = Some(q);
                    break;
                }
            }
        }
        (b.me, b.draw) = (next.unwrap_or((me + 1) % 4), next.is_none());
    }
}

/// On your turn, trade natural tiles you hold for jokers in anyone's exposed groups. If `careful`, only
/// when that leaves you no further from a hand. Trades at most `most` of each tile.
fn swap_jokers(c: &Card, p: &mut [Player], me: usize, table: &mut Rack, careful: bool, mut most: Rack) {
    // How far away the player is, worked out only if there turns out to be something to swap.
    let mut from = None;
    for q in 0..4 {
        for i in 0..p[q].melds.len() {
            let t = p[q].melds[i].t;
            while p[q].melds[i].jokers > 0 && p[me].rack[t] > 0 && most[t] > 0 {
                // A finished hand stays as it is: a swap could break it, or cost it the jokerless double.
                if p[me].win_value(c, &p[me].rack) > 0 {
                    return;
                }
                let mut after = p[me].rack;
                after[t] -= 1;
                after[JOKER] += 1;
                if careful {
                    let now = from.unwrap_or_else(|| p[me].nearest(c, &p[me].rack));
                    let then = p[me].nearest(c, &after);
                    from = Some(now.min(then));
                    if then > now {
                        break;
                    }
                }
                p[me].rack = after;
                most[t] -= 1;
                p[me].age = FAR as u32;
                p[q].melds[i].jokers -= 1;
                table[t] += 1;
                table[JOKER] -= 1;
            }
        }
    }
}

/// The best group to expose with this discard: its size, and the outlook after over the outlook before.
/// Size 0 means nothing brings the player closer.
fn best_call(c: &Card, tb: &Table, d: &mut Desk, q: usize, t: usize, table: &Rack, r: &mut Rng) -> (u8, f32) {
    let live = unseen(&d.p[q].rack, table);
    if tb.p.sticky {
        settle(c, tb, d, q, &live, r);
    }
    let Desk { p, scan: after, pool, .. } = d;
    let p = &mut p[q];
    let scan = &mut p.scan;
    let hands = p.goal.as_ref().map_or(&p.short[..], std::slice::from_ref);
    scan.run(c, tb, &p.rack, &live, &p.done, hands);
    let before = scan.best;
    if before > tb.p.call_at || before == FAR {
        return (0, 0.0);
    }
    let (mut size, mut high) = (0, -1.0);
    for n in 3..=6 {
        let fits = |&&h: &&u16| c.calls[h as usize] >> t & 1 == 1 && c.has(h as usize, t, n);
        let nat = p.rack[t].min(n - 1);
        let jokers = n - 1 - nat;
        if jokers > p.rack[JOKER].min(tb.p.call_jokers) || is_done(&p.done, t, n) || !scan.near.iter().any(|h| fits(&h)) {
            continue;
        }
        pool.clear();
        pool.extend(hands.iter().filter(|h| p.goal.is_some() || fits(h)));
        let mut rack = p.rack;
        rack[t] -= nat;
        rack[JOKER] -= jokers;
        let mut done = p.done;
        done[t] |= 1 << n;
        after.run(c, tb, &rack, &live, &done, pool);
        if after.best < before && after.total > high {
            (size, high) = (n, after.total);
        }
    }
    (size, if scan.total > 0.0 { high / scan.total } else { 0.0 })
}

/// Exposes a group of `n` tiles t using the discard.
pub(crate) fn expose(c: &Card, p: &mut Player, t: usize, n: u8, table: &mut Rack) {
    let nat = p.rack[t].min(n - 1);
    let jokers = n - 1 - nat;
    p.rack[t] -= nat;
    p.rack[JOKER] -= jokers;
    p.done[t] |= 1 << n;
    p.melds.push(Meld { t, n, jokers });
    table[t] += nat;
    table[JOKER] += jokers;
    p.cand.retain(|&h| !c.hand[h as usize].concealed && c.has(h as usize, t, n));
    p.age = FAR as u32;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card::{CARD_A, CARD_B};
    use crate::tiles::{FLOWER, parse_tiles};

    fn tables(names: [&str; 4]) -> [Table; 4] {
        names.map(|n| Table::new(Policy::parse(n).unwrap()))
    }

    #[test]
    fn payments_add_up_to_nothing() {
        for w in 0..4 {
            for thrower in [None, Some(0), Some(1), Some(2), Some(3)] {
                if thrower != Some(w) {
                    let o = Outcome::new(Some(w), thrower, 25, 10);
                    assert_eq!(o.net.iter().sum::<i64>(), 0);
                    assert_eq!(o.net[w], if thrower.is_none() { 150 } else { 100 });
                }
            }
        }
    }

    #[test]
    fn a_swap_never_gives_up_a_finished_hand() {
        let c = Card::read("25 - FF 222d 444d 666b 888b").unwrap();
        let mut p: Vec<Player> = (0..4).map(|_| Player::new(&c)).collect();
        p[0].rack = parse_tiles("F F 2d 2d 2d 4d 4d 4d 6b 6b 6b 8b 8b 8b").unwrap();
        p[1].melds.push(Meld { t: FLOWER, n: 4, jokers: 1 });
        let mut table = NOTHING;
        table[JOKER] = 1;
        table[FLOWER] = 3;
        swap_jokers(&c, &mut p, 0, &mut table, true, COPIES);
        assert_eq!((p[0].rack[FLOWER], p[0].rack[JOKER]), (2, 0));
        // Nor does it take a joker into a jokerless one, even from a player who always swaps.
        p[0].rack = parse_tiles("F F 2d 2d 2d 4d 4d 4d 6b 6b 6b 8b 8b 8b").unwrap();
        p[2].melds.push(Meld { t: 1, n: 3, jokers: 2 });
        table[JOKER] += 2;
        table[1] += 1;
        for careful in [true, false] {
            swap_jokers(&c, &mut p, 0, &mut table, careful, COPIES);
            assert_eq!(p[0].win_value(&c, &p[0].rack), 50);
        }
        // A spare flower is worth swapping.
        p[0].rack = parse_tiles("F F F 2d 2d 4d 4d 4d 6b 6b 6b 8b 8b 8b").unwrap();
        swap_jokers(&c, &mut p, 0, &mut table, true, COPIES);
        assert_eq!((p[0].rack[FLOWER], p[0].rack[JOKER], p[1].melds[0].jokers), (2, 1, 0));
    }

    #[test]
    fn watching_a_game_or_measuring_its_luck_does_not_change_it() {
        let c = Card::read(CARD_B).unwrap();
        let (mut quiet, mut noted) = (Desk::new(&c), Desk::new(&c));
        noted.measure = true;
        let tb = tables(["expert", "table", "beginner", "careful"]);
        let mut log = Log::default();
        for seed in 0..20 {
            let dealer = seed as usize % 4;
            let a = play(&c, tb.each_ref(), &mut quiet, seed, dealer, None);
            assert_eq!(a, play(&c, tb.each_ref(), &mut noted, seed, dealer, Some(&mut log)));
        }
    }

    #[test]
    fn no_tiles_appear_or_vanish() {
        let c = Card::read(CARD_A).unwrap();
        let mut d = Desk::new(&c);
        for names in [["solid", "race", "beginner", "table"], ["careful", "calculator", "race", "gambler"]] {
            let tb = tables(names);
            for seed in 0..40 {
                let o = play(&c, tb.each_ref(), &mut d, seed, seed as usize % 4, None);
                assert_eq!(o.net.iter().sum::<i64>(), 0);
                let mut seen = NOTHING;
                for p in &d.p {
                    let held: u8 = p.rack.iter().sum::<u8>() + p.melds.iter().map(|m| m.n).sum::<u8>();
                    assert!(held == 13 || held == 14);
                    (0..KINDS).for_each(|t| seen[t] += p.rack[t]);
                    for m in &p.melds {
                        seen[m.t] += m.n - m.jokers;
                        seen[JOKER] += m.jokers;
                    }
                }
                assert!((0..KINDS).all(|t| seen[t] <= COPIES[t]));
            }
        }
    }
}
