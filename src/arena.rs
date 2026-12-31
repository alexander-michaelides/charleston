//! Comparing players over many games, on every core.

use crate::card::Card;
use crate::eval::Table;
use crate::game::{Desk, play};
use crate::policy::Policy;
use crate::rng::mix;
use std::sync::atomic::{AtomicU64, Ordering};

/// The first game number for a seed.
pub(crate) fn first(seed: u64) -> u64 {
    seed.wrapping_mul(1_000_003)
}

/// Runs `step` for 0..n on `threads` threads, each with its own state, and returns the states.
pub(crate) fn spread<W: Send>(threads: usize, n: u64, make: impl Fn() -> W + Sync, step: impl Fn(&mut W, u64) + Sync) -> Vec<W> {
    let next = AtomicU64::new(0);
    std::thread::scope(|s| {
        let work = || {
            let mut state = make();
            loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= n {
                    return state;
                }
                step(&mut state, i);
            }
        };
        let hands: Vec<_> = (0..threads.max(1)).map(|_| s.spawn(work)).collect();
        hands.into_iter().map(|h| h.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
    })
}

/// A mean with its standard error, from whole-number results so that the order never matters.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Total {
    pub n: i64,
    pub sum: i64,
    pub sq: i64,
}

impl Total {
    pub fn add(&mut self, x: i64) {
        self.merge(Total { n: 1, sum: x, sq: x * x });
    }

    pub fn merge(&mut self, o: Total) {
        self.n += o.n;
        self.sum += o.sum;
        self.sq += o.sq;
    }

    pub fn mean(&self) -> f64 {
        self.sum as f64 / self.n as f64
    }

    pub fn se(&self) -> f64 {
        let m = self.mean();
        ((self.sq as f64 / self.n as f64 - m * m).max(0.0) / self.n as f64).sqrt()
    }
}

/// One player's results. `gain` is measured against the first player on exactly the same walls, which
/// cancels most of the luck.
#[derive(Clone, Copy, Default)]
pub struct Tally {
    pub points: Total,
    pub gain: Total,
    pub wins: i64,
    pub fed: i64,
    pub walls: i64,
    pub value: i64,
}

/// Three opponents.
pub type Foes = [Policy; 3];

pub(crate) fn tables(foes: &[Foes]) -> Vec<[Table; 3]> {
    foes.iter().map(|f| f.clone().map(Table::new)).collect()
}

/// Who sits where in game g when one player is followed: its seat, the dealer, and the four players.
pub(crate) fn seating<'a>(g: u64, hero: &'a Table, foes: &'a [[Table; 3]]) -> (usize, usize, [&'a Table; 4]) {
    let seat = g as usize % 4;
    let table = &foes[(mix(g) % foes.len() as u64) as usize];
    let who = std::array::from_fn(|s| if s == seat { hero } else { &table[(s + 3 - seat) % 4] });
    (seat, (g / 4) as usize % 4, who)
}

/// Seats every hero in turn against the same opponents and walls.
pub fn compare(c: &Card, heroes: &[Policy], foes: &[Foes], games: u64, seed: u64, threads: usize) -> Vec<Tally> {
    let heroes: Vec<Table> = heroes.iter().cloned().map(Table::new).collect();
    let foes = tables(foes);
    let blank = vec![Tally::default(); heroes.len()];
    let parts = spread(
        threads,
        games,
        || (Desk::new(c), blank.clone()),
        |(d, out), i| {
            let g = first(seed) + i;
            let mut base = 0;
            for (i, hero) in heroes.iter().enumerate() {
                let (seat, dealer, who) = seating(g, hero, &foes);
                let o = play(c, who, d, g, dealer, None);
                let x = o.net[seat];
                if i == 0 {
                    base = x;
                }
                let a = &mut out[i];
                a.points.add(x);
                a.gain.add(x - base);
                if o.winner == Some(seat) {
                    a.wins += 1;
                    a.value += o.value;
                }
                a.walls += o.winner.is_none() as i64;
                a.fed += (o.thrower == Some(seat)) as i64;
            }
        },
    );
    let mut out = blank;
    for (_, part) in parts {
        for (o, a) in out.iter_mut().zip(part) {
            o.points.merge(a.points);
            o.gain.merge(a.gain);
            o.wins += a.wins;
            o.fed += a.fed;
            o.walls += a.walls;
            o.value += a.value;
        }
    }
    out
}

/// Two players in two seats each.
#[derive(Clone, Default)]
pub struct Duel {
    pub deals: u64,
    /// Four times what a seat of the first player earns over a seat of the second, per hand.
    total: Total,
    pub wins: [i64; 2],
    pub fed: [i64; 2],
    pub walls: i64,
    /// With luck measured: each deal's edge before and after taking luck off.
    pub adjusted: Vec<(f64, f64)>,
}

impl Duel {
    /// What a seat of the first player earns over a seat of the second, per hand.
    pub fn edge(&self) -> f64 {
        self.total.mean() / 4.0
    }

    pub fn se(&self) -> f64 {
        self.total.se() / 4.0
    }

    /// The edge with luck taken off, its standard error, and how many times fewer deals it needs.
    pub fn adjusted_edge(&self) -> (f64, f64, f64) {
        let n = self.adjusted.len() as f64;
        let stats = |f: fn(&(f64, f64)) -> f64| {
            let mean = self.adjusted.iter().map(f).sum::<f64>() / n;
            (mean, self.adjusted.iter().map(|x| (f(x) - mean).powi(2)).sum::<f64>() / (n - 1.0))
        };
        let (mean, var) = stats(|x| x.1);
        (mean, (var / n).sqrt(), stats(|x| x.0).1 / var)
    }
}

/// Plays every deal twice with the seats swapped, so neither side can be dealt better tiles. If `luck`,
/// also measures every draw's luck, which takes about 60 times as long.
pub fn duel(c: &Card, a: &Policy, b: &Policy, deals: u64, seed: u64, threads: usize, luck: bool) -> Duel {
    let two = [Table::new(a.clone()), Table::new(b.clone())];
    let make = || {
        let mut d = Desk::new(c);
        d.measure = luck;
        (d, Duel::default(), Vec::new())
    };
    let parts = spread(threads, deals, make, |(d, out, rows), i| {
        let g = first(seed) + i;
        let (mut x, mut lucky) = (0, 0.0);
        for side in 0..2 {
            let owner = |s: usize| (s + side) % 2;
            let o = play(c, std::array::from_fn(|s| &two[owner(s)]), d, g, g as usize % 4, None);
            for s in 0..4 {
                let sign = if owner(s) == 0 { 1 } else { -1 };
                x += sign * o.net[s];
                lucky += sign as f64 * d.luck[s];
                out.wins[owner(s)] += (o.winner == Some(s)) as i64;
                out.fed[owner(s)] += (o.thrower == Some(s)) as i64;
            }
            out.walls += o.winner.is_none() as i64;
        }
        out.total.add(x);
        if luck {
            rows.push((g, x as f64 / 4.0, (x as f64 - lucky) / 4.0));
        }
    });
    let mut out = Duel { deals, ..Duel::default() };
    let mut rows = Vec::new();
    for (_, p, r) in parts {
        out.total.merge(p.total);
        out.walls += p.walls;
        for i in 0..2 {
            out.wins[i] += p.wins[i];
            out.fed[i] += p.fed[i];
        }
        rows.extend(r);
    }
    // In order of deal, so the sums come out the same however the work was shared.
    rows.sort_by_key(|r| r.0);
    out.adjusted = rows.into_iter().map(|r| (r.1, r.2)).collect();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card::CARD_A;

    #[test]
    fn a_duel_against_yourself_is_a_draw() {
        let c = Card::read(CARD_A).unwrap();
        let p = Policy::expert();
        let r = duel(&c, &p, &p, 64, 5, 4, false);
        assert_eq!((r.edge(), r.se()), (0.0, 0.0));
        assert_eq!(r.wins[0], r.wins[1]);
    }

    #[test]
    fn the_same_seed_gives_the_same_result_on_any_number_of_threads() {
        let c = Card::read(CARD_A).unwrap();
        let (a, b) = (Policy::expert(), Policy::named("solid").unwrap());
        let [one, many] = [1, 7].map(|threads| duel(&c, &a, &b, 24, 9, threads, true));
        assert_eq!((one.total, one.adjusted), (many.total, many.adjusted));
    }

    #[test]
    fn a_player_seated_against_copies_of_itself_breaks_even() {
        let c = Card::read(CARD_A).unwrap();
        let solid = Policy::named("solid").unwrap();
        let r = compare(&c, &[solid.clone(), solid.clone()], &[[solid.clone(), solid.clone(), solid]], 256, 3, 4);
        assert_eq!(r[0].points.n, 256);
        // The same player on the same walls gets exactly the same results.
        assert_eq!((r[1].gain.sum, r[1].gain.sq), (0, 0));
        assert!(r[0].points.mean().abs() < 4.0 * r[0].points.se());
    }
}
