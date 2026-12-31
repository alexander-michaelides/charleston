//! Telling skill from luck.
//!
//! Before every draw, the tile that came is compared with every tile that could have come: the seats
//! play each one up to the next draw, and [`Eye`] judges where that leaves them. What the real tile gave
//! beyond the average is luck. The wall is in random order whatever anyone does, so luck averages zero,
//! and taking it off a score leaves the same expected result with less noise.
//!
//! Poker has used the same idea since AIVAT (Burch et al., 2016). It needs every hand and the wall, so it
//! works for simulations and recorded games, not from one seat at a real table.

use crate::card::Card;
use crate::eval::{Scan, Table};
use crate::game::{Board, Desk, Player, Thrown, play_on};
use crate::policy::Policy;
use crate::rng::Rng;
use crate::search::Dream;
use crate::tiles::{KINDS, Rack, TILES, unseen};

/// Who is winning, seeing all four hands: one small formula, fitted to finished games on card A.
///
/// Each seat gets a score from its outlook and its winning tiles; the chances are the scores' shares,
/// with a share for nobody winning.
pub struct Eye {
    tb: Table,
    /// Each seat's scorer as it sees the table, and with only the wall's tiles to come.
    seen: [Scan; 4],
    real: [Scan; 4],
}

/// Weights for: a constant; m, the log of the outlook as the seat sees it; w, the same with only the wall's
/// tiles to come; l, the log of the wall's size; m * l; w * l; the wall; m * wall; w * wall; being one away;
/// winning tiles in the wall; their share of it; one away with none left; winning tiles in other hands;
/// one away * l; two away; exp(m / 2); exp(w / 2); exposed groups; then sitting 1, 2 and 3 seats after the drawer.
const WEIGHTS: [f64; 22] = [
    -4.66534, 0.18062, 0.28358, 2.04514, 0.08135, -0.03949, -0.04357, -0.23148, 0.09262, 1.44543, 0.05863, 5.4053, 0.33374,
    -0.04366, -0.20418, 0.27426, -1.36682, 1.72033, -0.02127, -0.05282, -0.0943, -0.14274,
];
/// What a win is worth to the winner on average, all payments counted; the others pay a third each.
const PRIZE: f64 = 138.0;

impl Eye {
    pub(crate) fn new(c: &Card) -> Eye {
        let scans = || std::array::from_fn(|_| Scan::new(c));
        Eye { tb: Table::new(Policy::expert()), seen: scans(), real: scans() }
    }

    /// Each seat's chance of winning when `b.me` is about to draw.
    fn odds(&mut self, c: &Card, ps: &[Player], b: &Board) -> [f64; 4] {
        let mut out = [0.0; 4];
        if b.at >= TILES {
            return out;
        }
        let mut left: Rack = [0; KINDS];
        b.wall[b.at..].iter().for_each(|&t| left[t as usize] += 1);
        let wall = (TILES - b.at) as f64;
        let l = (wall + 1.0).ln();
        let mut all = 1.0;
        for k in 0..4 {
            let q = (b.me + k) % 4;
            let p = &ps[q];
            let (seen, real) = (&mut self.seen[q], &mut self.real[q]);
            seen.run(c, &self.tb, &p.rack, &unseen(&p.rack, &b.table), &p.done, &p.cand);
            real.run(c, &self.tb, &p.rack, &left, &p.done, &p.cand);
            let m = (seen.total as f64 + 1e-9).ln().max(-14.0);
            let w = (real.total as f64 + 1e-9).ln().max(-14.0);
            let (mut outs, mut held) = (0.0, 0.0);
            for t in (0..KINDS).filter(|&t| seen.waits >> t & 1 == 1) {
                outs += left[t] as f64;
                held += (0..4).filter(|&x| x != q).map(|x| ps[x].rack[t] as f64).sum::<f64>();
            }
            let one = if seen.best == 1 { 1.0 } else { 0.0 };
            let [mut turn1, mut turn2, mut turn3] = [0.0; 3];
            match k {
                1 => turn1 = 1.0,
                2 => turn2 = 1.0,
                3 => turn3 = 1.0,
                _ => {}
            }
            let x = [
                1.0,
                m,
                w,
                l,
                m * l,
                w * l,
                wall / 50.0,
                m * wall / 50.0,
                w * wall / 50.0,
                one,
                outs,
                outs / wall,
                if outs == 0.0 { one } else { 0.0 },
                held,
                one * l,
                if seen.best == 2 { 1.0 } else { 0.0 },
                (m / 2.0).exp(),
                (w / 2.0).exp(),
                p.melds.len() as f64,
                turn1,
                turn2,
                turn3,
            ];
            let score: f64 = x.iter().zip(&WEIGHTS).map(|(x, w)| x * w).sum();
            out[q] = score.min(30.0).exp();
            all += out[q];
        }
        out.map(|x| x / all)
    }

    /// What each seat stands to gain, in points.
    fn points(&mut self, c: &Card, ps: &[Player], b: &Board) -> [f64; 4] {
        let p = self.odds(c, ps, b);
        let all: f64 = p.iter().sum();
        p.map(|p| PRIZE * (p - (all - p) / 3.0))
    }
}

/// Plays on until `ahead` more draws have been made, then judges the position.
pub(crate) fn glimpse(
    c: &Card,
    tb: [&Table; 4],
    dream: &mut Dream,
    b: &mut Board,
    ahead: usize,
    from: Option<Thrown>,
    r: &mut Rng,
) -> [f64; 4] {
    b.stop = b.at + ahead;
    match play_on(c, tb, &mut dream.desk, b, from, r, None) {
        Some(o) => o.net.map(|x| x as f64),
        None => dream.eye.points(c, &dream.desk.p, b),
    }
}

/// How much luck each seat gets from the tile about to be drawn.
pub(crate) fn of_draw(c: &Card, tb: [&Table; 4], d: &mut Desk, b: &Board) -> [f64; 4] {
    let mut dream = d.dream.take().unwrap_or_else(|| Box::new(Dream::new(c)));
    let mut count = [0; KINDS];
    let mut place = [0; KINDS];
    for (i, &t) in b.wall.iter().enumerate().skip(b.at) {
        count[t as usize] += 1;
        place[t as usize] = i;
    }
    let left = (TILES - b.at) as f64;
    let mut out = [0.0; 4];
    for t in (0..KINDS).filter(|&t| count[t] > 0) {
        for (p, q) in dream.desk.p.iter_mut().zip(&d.p) {
            p.copy_from(q);
        }
        let mut go = *b;
        go.wall.swap(b.at, place[t]);
        let v = glimpse(c, tb, &mut dream, &mut go, 1, None, &mut Rng::new(b.at as u64));
        let came = if t == b.wall[b.at] as usize { 1.0 } else { 0.0 };
        (0..4).for_each(|q| out[q] += (came - count[t] as f64 / left) * v[q]);
    }
    d.dream = Some(dream);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card::CARD_A;
    use crate::game::play;

    #[test]
    fn luck_is_shared_out_and_averages_nothing() {
        let c = Card::read(CARD_A).unwrap();
        let tb = Table::new(Policy::expert());
        let mut d = Desk::new(&c);
        d.measure = true;
        let n = 200;
        let (mut sum, mut sq) = (0.0, 0.0);
        for seed in 0..n {
            play(&c, [&tb; 4], &mut d, seed, 0, None);
            assert!(d.luck.iter().sum::<f64>().abs() < 1e-6);
            sum += d.luck[0];
            sq += d.luck[0] * d.luck[0];
        }
        let n = n as f64;
        let mean = sum / n;
        assert!(sq / n > 100.0 && mean.abs() < 4.0 * (sq / n / n).sqrt());
    }
}
