//! Deciding by imagining: deal the tiles this player can't see at random, try each choice on the same
//! deals, and keep the one that leaves it best off. Shared deals cancel most of the luck.
//!
//! Nothing hidden is looked at: `imagine` reads the other racks only for their size.

use crate::card::Card;
use crate::eval::{Scan, Table};
use crate::game::{Board, Desk, Player, Thrown, expose, top_of};
use crate::luck::{Eye, glimpse};
use crate::rng::Rng;
use crate::tiles::{KINDS, Rack, TILES, unseen};

/// What imagining needs: a table to play on, a judge, and the deal being tried.
pub(crate) struct Dream {
    pub desk: Desk,
    pub eye: Eye,
    deal: Vec<Player>,
    scan: Scan,
}

impl Dream {
    pub fn new(c: &Card) -> Dream {
        let mut desk = Desk::new(c);
        desk.imagining = true;
        Dream { desk, eye: Eye::new(c), deal: (0..4).map(|_| Player::new(c)).collect(), scan: Scan::new(c) }
    }

    /// Puts the imagined deal back on the table.
    fn set_up(&mut self) {
        for (p, q) in self.desk.p.iter_mut().zip(&self.deal) {
            p.copy_from(q);
        }
    }
}

/// Sets up `dream.deal` as one way the hidden tiles could lie, and returns the wall that goes with it.
#[allow(clippy::too_many_arguments)]
fn imagine(
    c: &Card,
    tb: &Table,
    real: &[Player],
    dream: &mut Dream,
    b: &Board,
    me: usize,
    live: &Rack,
    r: &mut Rng,
) -> [u8; TILES] {
    let mut left = *live;
    let scan = &mut dream.scan;
    for (q, (p, deal)) in real.iter().zip(&mut dream.deal).enumerate() {
        deal.copy_from(p);
        deal.age = u32::MAX;
        if q == me {
            continue;
        }
        let n: usize = p.rack.iter().map(|&x| x as usize).sum();
        let mut pool: Vec<u8> = Vec::with_capacity(TILES);
        for (t, &k) in left.iter().enumerate() {
            pool.extend((0..k).map(|_| t as u8));
        }
        // Improve a random rack the way a player does: take three tiles, let go of the three least useful.
        let mut rack: Rack = [0; KINDS];
        let mut used = 0;
        let rounds = (tb.p.settle + tb.p.learn * p.turn as f32 + r.unit()) as usize;
        for i in 0..(n + 3 * rounds).min(pool.len()) {
            let k = i + r.below(pool.len() - i);
            pool.swap(i, k);
            rack[pool[i] as usize] += 1;
            used += 1;
            if used < n + 3 {
                continue;
            }
            scan.run(c, tb, &rack, &left, &p.done, &p.cand);
            let mut u = scan.throws(c, tb, &rack);
            for _ in 0..3 {
                let low = top_of(&u).expect("a rack being improved holds tiles");
                rack[low] -= 1;
                if rack[low] == 0 {
                    u[low] = -1.0;
                }
            }
            used -= 3;
        }
        // The pool ran out half way through an improvement.
        for t in (0..KINDS).cycle() {
            if used <= n {
                break;
            }
            if rack[t] > 0 {
                rack[t] -= 1;
                used -= 1;
            }
        }
        deal.rack = rack;
        (0..KINDS).for_each(|t| left[t] -= rack[t]);
    }
    let mut wall = b.wall;
    let mut end = b.at;
    for (t, &k) in left.iter().enumerate() {
        wall[end..end + k as usize].fill(t as u8);
        end += k as usize;
    }
    debug_assert_eq!(end, TILES, "the imagined wall must replace all of the real one");
    for i in b.at..end {
        wall.swap(i, i + r.below(end - i));
    }
    wall
}

const WIDEST: usize = 6;
/// Choices are compared after every this many imagined deals.
const ROUND: u32 = 8;

/// Results of several choices over the same imagined deals. Keeping the cross products gives the
/// uncertainty of each difference, which is far smaller than that of each result.
#[derive(Default)]
struct Tries {
    n: u32,
    sum: [f64; WIDEST],
    cross: [[f64; WIDEST]; WIDEST],
    out: [bool; WIDEST],
}

impl Tries {
    fn add(&mut self, x: [f64; WIDEST]) {
        self.n += 1;
        for i in 0..WIDEST {
            self.sum[i] += x[i];
            for j in 0..WIDEST {
                self.cross[i][j] += x[i] * x[j];
            }
        }
    }

    /// The best choice so far, counting the formula's opinion `prior` as `trust` deals, with the choices
    /// clearly behind it struck out. Also says how many are left.
    fn sift(&mut self, prior: &[f64], trust: f64, sure: f64) -> (usize, usize) {
        let n = self.n as f64;
        let value = |i: usize| (self.sum[i] + trust * prior[i]) / (n + trust);
        let running = (0..prior.len()).filter(|&i| !self.out[i]);
        let best = running.reduce(|a, b| if value(b) > value(a) { b } else { a }).unwrap_or(0);
        let behind: Vec<usize> = (0..prior.len())
            .filter(|&i| !self.out[i] && i != best)
            .filter(|&i| {
                let mean = (self.sum[best] - self.sum[i]) / n;
                let spread = (self.cross[best][best] + self.cross[i][i] - 2.0 * self.cross[best][i]) / n - mean * mean;
                let se = (spread.max(0.0) / n).sqrt() * n / (n + trust);
                value(best) - value(i) > sure * se
            })
            .collect();
        behind.iter().for_each(|&i| self.out[i] = true);
        (best, (0..prior.len()).filter(|&i| !self.out[i]).count())
    }
}

/// Tries every choice on the same imagined deals and returns the best. `start` makes choice i on the
/// imagined table and says where play goes on from.
#[allow(clippy::too_many_arguments)]
fn compare(
    c: &Card,
    tb: &Table,
    d: &mut Desk,
    b: &Board,
    me: usize,
    live: &Rack,
    prior: &[f64],
    r: &mut Rng,
    start: impl Fn(usize, &mut Desk, &mut Board) -> Option<Thrown>,
) -> usize {
    let mut dream = d.dream.take().unwrap_or_else(|| Box::new(Dream::new(c)));
    let plain = tb.plain.as_deref().unwrap_or(tb);
    let mut tries = Tries::default();
    let mut best = 0;
    while tries.n < tb.p.worlds {
        let wall = imagine(c, plain, &d.p, &mut dream, b, me, live, r);
        for (q, p) in dream.deal.iter_mut().enumerate() {
            // Someone about to throw looks once the tile is gone.
            if q != me || me != b.me {
                let sees = unseen(&p.rack, &b.table);
                p.look(c, plain, &sees);
            }
        }
        // Every choice also meets the same later chances.
        let chances = r.next_u64();
        let mut got = [0.0; WIDEST];
        for i in (0..prior.len()).filter(|&i| !tries.out[i]) {
            let mut go = Board { wall, ..*b };
            dream.set_up();
            let from = start(i, &mut dream.desk, &mut go);
            got[i] = glimpse(c, [plain; 4], &mut dream, &mut go, tb.p.ahead, from, &mut Rng::new(chances))[me];
        }
        tries.add(got);
        if tries.n % ROUND == 0 || tries.n == tb.p.worlds {
            let left;
            (best, left) = tries.sift(prior, tb.p.trust as f64, tb.p.sure as f64);
            if left < 2 {
                break;
            }
        }
    }
    d.dream = Some(dream);
    best
}

/// Picks between the throws the formula likes best. `worth` is its estimate of each, in points.
#[allow(clippy::too_many_arguments)]
pub(crate) fn throw(
    c: &Card,
    tb: &Table,
    d: &mut Desk,
    b: &Board,
    worth: &[f32; KINDS],
    favourite: usize,
    live: &Rack,
    r: &mut Rng,
) -> usize {
    let me = b.me;
    let mut picks: Vec<usize> = (0..KINDS).filter(|&t| worth[t] > worth[favourite] - tb.p.gap).collect();
    picks.sort_by(|&a, &b| worth[b].total_cmp(&worth[a]));
    picks.truncate(tb.p.wide.min(WIDEST));
    if picks.len() < 2 {
        return favourite;
    }
    let prior: Vec<f64> = picks.iter().map(|&t| worth[t] as f64).collect();
    let plain = tb.plain.as_deref().unwrap_or(tb);
    let best = compare(c, tb, d, b, me, live, &prior, r, |i, desk, go| {
        let p = &mut desk.p[me];
        p.rack[picks[i]] -= 1;
        go.table[picks[i]] += 1;
        p.look(c, plain, live);
        Some(Thrown { t: picks[i], first: 1 })
    });
    picks[best]
}

/// Whether seat q should take the throw for a group of `n`, or let it go. `gain` is how much the formula likes it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn call(
    c: &Card,
    tb: &Table,
    d: &mut Desk,
    b: &Board,
    q: usize,
    thrown: Thrown,
    n: u8,
    gain: f32,
    r: &mut Rng,
) -> bool {
    if gain < 0.5 {
        return false;
    }
    let live = unseen(&d.p[q].rack, &b.table);
    // The formula calls once `gain` passes its margin.
    let prior = [0.0, 10.0 * (gain / tb.p.margin.max(0.01)).ln() as f64];
    let best = compare(c, tb, d, b, q, &live, &prior, r, |take, desk, go| {
        if take == 0 {
            return Some(Thrown { first: thrown.first + 1, ..thrown });
        }
        expose(c, &mut desk.p[q], thrown.t, n, &mut go.table);
        (go.me, go.draw) = (q, false);
        None
    });
    best == 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card::CARD_A;
    use crate::game::{choose, play};
    use crate::policy::Policy;
    use crate::tiles::shuffled;

    #[test]
    fn searching_players_finish_legal_games() {
        let c = Card::read(CARD_A).unwrap();
        let mut d = Desk::new(&c);
        let seer = Table::new(Policy::parse("seer,worlds=8").unwrap());
        let deep = Table::new(Policy::parse("seer,worlds=4,ahead=99").unwrap());
        let plain = Table::new(Policy::expert());
        for seed in 0..6 {
            let o = play(&c, [&seer, &plain, &deep, &plain], &mut d, seed, 0, None);
            assert_eq!(o.net.iter().sum::<i64>(), 0);
        }
    }

    /// Seat 0 holds the same tiles in every version of a deal; the other racks and the wall differ.
    fn deal(c: &Card, tb: &Table, seed: u64, version: u64, mine: usize) -> (Desk, Board) {
        let mut wall = shuffled(&mut Rng::new(seed));
        Rng::new(100 + version).shuffle(&mut wall[mine..]);
        let mut d = Desk::new(c);
        let mut at = 0;
        let table = [0; KINDS];
        for (q, p) in d.p.iter_mut().enumerate() {
            let n = if q == 0 { mine } else { 13 };
            wall[at..at + n].iter().for_each(|&t| p.rack[t as usize] += 1);
            at += n;
            p.look(c, tb, &unseen(&p.rack.clone(), &table));
        }
        (d, Board { wall, at, table, me: 0, draw: false, stop: usize::MAX })
    }

    #[test]
    fn decisions_do_not_depend_on_where_the_hidden_tiles_really_are() {
        let c = Card::read(CARD_A).unwrap();
        let tb = Table::new(Policy::parse("seer,worlds=16").unwrap());
        for seed in 0..12 {
            let throw = |version| {
                let (mut d, b) = deal(&c, &tb, seed, version, 14);
                let live = unseen(&d.p[0].rack, &b.table);
                let u = d.p[0].throws(&c, &tb, &live);
                choose(&c, &tb, &mut d, &b, &u, &live, &mut Rng::new(9))
            };
            assert_eq!(throw(0), throw(1));
            // Seat 2 throws a tile seat 0 has two of. Search must see the same prospects either way.
            let call = |version| {
                let (mut d, mut b) = deal(&c, &tb, seed, version, 13);
                let t = (0..KINDS).find(|&t| d.p[0].rack[t] == 2)?;
                b.table[t] += 1;
                b.at += 1;
                b.me = 2;
                Some(
                    [0.9, 1.0, 1.1, 1.2, 1.3]
                        .map(|gain| call(&c, &tb, &mut d, &b, 0, Thrown { t, first: 2 }, 3, gain, &mut Rng::new(9))),
                )
            };
            assert_eq!(call(0), call(1));
        }
    }
}
