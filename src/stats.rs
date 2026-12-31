//! Following one player through many games, for studying strategy.

use crate::arena::{Foes, first, seating, spread, tables};
use crate::card::Card;
use crate::eval::Table;
use crate::game::{Desk, Log, play};
use crate::policy::Policy;
use crate::tiles::JOKER;

/// Counts from many games. Every `_n` counts cases and `_hit` successes, flattened row by row.
#[derive(Clone)]
pub struct Study {
    pub games: i64,
    pub wins: i64,
    pub self_picks: i64,
    pub walls: i64,
    pub draws: i64,
    /// Your chance of winning by `[tiles away 0..8][turn, in threes, 0..8]`.
    pub away: Counts,
    /// How often a throw was the winning tile, by `[number, wind, dragon, flower][copies the thrower could
    /// already see, 0..4][turns 1-8, 9-16, 17 on]`.
    pub throw: Counts,
    /// The same, by `[most groups exposed by any opponent, 0..5]` and the same turn ranges.
    pub melds: Counts,
    /// Tiles away after the deal and each Charleston pass: `[step 0..7][distance 0..10]`.
    pub pass: Vec<i64>,
    /// Winning by distance, and by jokers held, after the Charleston.
    pub start: Counts,
    pub joker: Counts,
    /// For fitting the chance of winning: `[ln outlook, 40 bins from -20 to 0][wall, 10 bins]`.
    pub fit: Counts,
}

#[derive(Clone)]
pub struct Counts {
    pub n: Vec<i64>,
    pub hit: Vec<i64>,
}

impl Counts {
    fn new(size: usize) -> Counts {
        Counts { n: vec![0; size], hit: vec![0; size] }
    }

    fn add(&mut self, i: usize, hit: bool) {
        self.n[i] += 1;
        self.hit[i] += hit as i64;
    }
}

fn plus(a: &mut [i64], b: &[i64]) {
    a.iter_mut().zip(b).for_each(|(a, b)| *a += b);
}

impl Study {
    fn new() -> Study {
        Study {
            games: 0,
            wins: 0,
            self_picks: 0,
            walls: 0,
            draws: 0,
            away: Counts::new(64),
            throw: Counts::new(48),
            melds: Counts::new(15),
            pass: vec![0; 70],
            start: Counts::new(10),
            joker: Counts::new(9),
            fit: Counts::new(400),
        }
    }

    fn counts(&mut self) -> [(&'static str, &mut Counts); 6] {
        [
            ("away", &mut self.away),
            ("throw", &mut self.throw),
            ("melds", &mut self.melds),
            ("start", &mut self.start),
            ("joker", &mut self.joker),
            ("fit", &mut self.fit),
        ]
    }

    fn merge(&mut self, mut b: Study) {
        self.games += b.games;
        self.wins += b.wins;
        self.self_picks += b.self_picks;
        self.walls += b.walls;
        self.draws += b.draws;
        plus(&mut self.pass, &b.pass);
        for ((_, a), (_, b)) in self.counts().into_iter().zip(b.counts()) {
            plus(&mut a.n, &b.n);
            plus(&mut a.hit, &b.hit);
        }
    }

    pub fn to_json(mut self) -> String {
        let mut out = format!(
            "{{\"games\":{},\"wins\":{},\"self_picks\":{},\"walls\":{},\"draws\":{},\n\"pass_n\":{:?}",
            self.games, self.wins, self.self_picks, self.walls, self.draws, self.pass
        );
        for (name, c) in self.counts() {
            out += &format!(",\n\"{name}_n\":{:?},\n\"{name}_hit\":{:?}", c.n, c.hit);
        }
        out + "}\n"
    }
}

pub fn study(c: &Card, hero: &Policy, foes: &[Foes], games: u64, seed: u64, threads: usize) -> Study {
    let hero = Table::new(hero.clone());
    let foes = tables(foes);
    let make = || (Desk::new(c), Log::default(), Study::new());
    let parts = spread(threads, games, make, |(d, log, s), i| {
        let g = first(seed) + i;
        let (seat, dealer, who) = seating(g, &hero, &foes);
        let o = play(c, who, d, g, dealer, Some(log));
        let won = o.winner == Some(seat);
        s.games += 1;
        s.wins += won as i64;
        s.draws += o.draws as i64;
        s.walls += o.winner.is_none() as i64;
        s.self_picks += (o.winner.is_some() && o.thrower.is_none()) as i64;
        for (step, &away) in log.pass_d[seat].iter().enumerate() {
            s.pass[step * 10 + away.min(9) as usize] += 1;
        }
        s.start.add(log.pass_d[seat][6].min(9) as usize, won);
        s.joker.add(log.pass_j[seat][6] as usize, won);
        for t in log.turns.iter().filter(|t| t.seat == seat) {
            s.away.add(t.away.min(7) as usize * 8 + (t.turn as usize - 1).min(23) / 3, won);
            let x = ((t.outlook + 1e-9).ln() * 1.6 / hero.p.k + 20.0) * 2.0;
            s.fit.add((x.max(0.0) as usize).min(39) * 10 + (t.wall / 10).min(9), won);
        }
        for t in log.throws.iter().filter(|t| t.tile != JOKER) {
            let kind = match t.tile {
                0..27 => 0,
                27..31 => 1,
                31..34 => 2,
                _ => 3,
            };
            let stage = ((t.turn as usize - 1) / 8).min(2);
            s.throw.add((kind * 4 + t.seen.min(3) as usize) * 3 + stage, t.hit);
            s.melds.add(t.melds.min(4) * 3 + stage, t.hit);
        }
    });
    parts.into_iter().fold(Study::new(), |mut all, (_, _, s)| {
        all.merge(s);
        all
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card::CARD_A;

    #[test]
    fn a_study_counts_every_game_once() {
        let c = Card::read(CARD_A).unwrap();
        let p = Policy::expert();
        let s = study(&c, &p, &[[p.clone(), p.clone(), p.clone()]], 64, 0, 4);
        let sum = |v: &[i64]| v.iter().sum::<i64>();
        assert_eq!(s.games, 64);
        assert_eq!((sum(&s.start.n), sum(&s.joker.n), sum(&s.start.hit)), (64, 64, s.wins));
        assert_eq!(sum(&s.pass), 64 * 7);
        assert!(s.wins + s.walls <= 64);
        // Nobody is one away before the Charleston has even begun more often than after it.
        assert!(s.pass[0] + s.pass[1] <= s.pass[60] + s.pass[61]);
    }
}
