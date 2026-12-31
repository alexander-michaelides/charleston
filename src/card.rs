//! Reading a card and expanding each line into every concrete hand it allows.
//!
//! One hand per line: `value flags pattern`. Flags: `S` = numbers may slide, `C` = concealed, `-` = none.
//! `x y z` are three different suits, `D` takes its suit letter, `0` is soap. Lines that start
//! with `#` are comments.

use crate::eval::BLOCKS;
use crate::rng::mix;
use crate::tiles::{COPIES, FLOWER, KINDS, Rack};
use std::collections::HashSet;

/// Original practice cards in the style of a yearly card, not the official one.
pub const CARD_A: &str = include_str!("../cards/a.txt");
/// Held back from tuning.
pub const CARD_B: &str = include_str!("../cards/b.txt");
/// Written after the strategy was settled, and used only for final tests.
pub const CARD_C: &str = include_str!("../cards/c.txt");

/// The most separate groups one 14-tile hand can have.
pub const STRIDE: usize = 14;

/// What scoring needs to know about one concrete hand, in half a cache line.
#[derive(Clone, Copy)]
#[repr(align(32))]
pub struct Hand {
    blocks: [u16; STRIDE],
    len: u8,
    pub value: u8,
    pub concealed: bool,
    /// Some tile is in two of the hand's blocks.
    pub twice: bool,
}

impl Hand {
    #[inline(always)]
    pub fn blocks(&self) -> &[u16] {
        &self.blocks[..(self.len as usize).min(STRIDE)]
    }
}

/// Every concrete hand on a card.
///
/// Hands share a small set of blocks ("three 5 dots"), so a rack is scored once per block and each hand
/// is a short list of block ids.
#[derive(Default)]
pub struct Card {
    // Blocks
    pub tile: Vec<u8>,
    pub size: Vec<u8>,
    /// Natural copies already claimed by earlier blocks of the same hand.
    pub prior: Vec<u8>,
    /// Three or more alike: jokers and calls are allowed.
    pub soft: Vec<bool>,
    /// Blocks sorted by tile: those of tile t are `by_tile[tile_at[t]..tile_at[t + 1]]`.
    pub tile_at: Vec<usize>,
    pub by_tile: Vec<u16>,
    // Hands
    pub hand: Vec<Hand>,
    /// Only pairs and singles: no jokers possible and no jokerless bonus.
    pub pairs: Vec<bool>,
    /// The card line each hand comes from.
    pub pattern: Vec<u8>,
    /// Bit t is set when the hand uses tile t.
    pub uses: Vec<u64>,
    /// Bit t is set when the hand has a group of tile t that may be exposed.
    pub calls: Vec<u64>,
    pub patterns: Vec<String>,
    /// The card as it was written, without comments.
    pub(crate) lines: Vec<String>,
    /// Tells cards apart.
    pub(crate) id: u64,
    /// Bit t is set when the hand needs a pair of tile t.
    pub needs_pair: Vec<u64>,
    /// Every hand's id.
    pub all: Vec<u16>,
}

/// One written group before suits and numbers are chosen.
struct Part {
    kind: u8,
    digit: u8,
    n: u8,
    suit: u8,
}

fn parts_of(pattern: &str) -> Result<Vec<Part>, String> {
    let mut out = Vec::new();
    let mut total = 0;
    for tok in pattern.split_whitespace() {
        let b = tok.as_bytes();
        let last = b[b.len() - 1];
        let suited = b.len() > 1 && b"xyzdbc".contains(&last);
        let body = if suited { &b[..b.len() - 1] } else { b };
        for run in body.chunk_by(|a, b| a == b) {
            let ch = run[0];
            let ok = if suited { ch.is_ascii_digit() || ch == b'D' } else { b"FNEWS".contains(&ch) };
            if !ok {
                return Err(format!("can't read '{tok}'"));
            }
            if run.len() > 6 {
                return Err(format!("'{tok}' has a group larger than six"));
            }
            let numbered = (b'1'..=b'9').contains(&ch);
            out.push(Part {
                kind: if numbered { b'1' } else { ch },
                digit: if numbered { ch - b'0' } else { 0 },
                n: run.len() as u8,
                suit: if suited { last } else { 0 },
            });
            total += run.len();
        }
    }
    if total != 14 {
        return Err(format!("'{pattern}' has {total} tiles, not 14"));
    }
    Ok(out)
}

impl Card {
    /// One of the practice cards by letter, or a card file.
    pub fn load(name: &str) -> Result<Card, String> {
        match name {
            "a" => Card::read(CARD_A),
            "b" => Card::read(CARD_B),
            "c" => Card::read(CARD_C),
            _ => Card::read(&std::fs::read_to_string(name).map_err(|e| format!("can't open card '{name}': {e}"))?),
        }
    }

    pub fn read(text: &str) -> Result<Card, String> {
        let mut c = Card::default();
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let mut f = line.splitn(3, char::is_whitespace);
            let (Some(value), Some(flags), Some(pattern)) = (f.next(), f.next(), f.next()) else {
                return Err(format!("expected 'value flags pattern', got '{line}'"));
            };
            let value: u8 = value.parse().map_err(|_| format!("bad value in '{line}'"))?;
            if value == 0 {
                return Err(format!("a hand must be worth something: '{line}'"));
            }
            if !["-", "S", "C", "SC", "CS"].contains(&flags) {
                return Err(format!("flags are S, C, SC or -, got '{flags}' in '{line}'"));
            }
            c.add_pattern(pattern.trim(), value, flags.contains('S'), flags.contains('C'))?;
            c.id = line.bytes().fold(mix(c.id), |id, b| mix(id ^ b as u64));
            c.lines.push(line.split_whitespace().collect::<Vec<_>>().join(" "));
        }
        if c.patterns.is_empty() {
            return Err("the card has no hands".into());
        }
        if c.blocks() > BLOCKS {
            return Err(format!("the card uses more than {BLOCKS} different groups"));
        }
        if c.hands() > u16::MAX as usize - 1 {
            return Err("the card has too many hands".into());
        }
        for t in 0..KINDS {
            c.tile_at.push(c.by_tile.len());
            c.by_tile.extend((0..c.tile.len()).filter(|&g| c.tile[g] as usize == t).map(|g| g as u16));
        }
        c.tile_at.push(c.by_tile.len());
        c.all = (0..c.hands() as u16).collect();
        Ok(c)
    }

    pub fn hands(&self) -> usize {
        self.hand.len()
    }

    pub fn blocks(&self) -> usize {
        self.tile.len()
    }

    /// The blocks of hand h.
    #[inline(always)]
    pub fn blocks_of(&self, h: usize) -> &[u16] {
        self.hand[h].blocks()
    }

    fn add_pattern(&mut self, pattern: &str, value: u8, slide: bool, concealed: bool) -> Result<(), String> {
        let parts = parts_of(pattern)?;
        let written = |suits: &[u8]| parts.iter().any(|p| p.kind != b'0' && suits.contains(&p.suit));
        if written(b"xyz") && written(b"dbc") {
            return Err(format!("'{pattern}' mixes x y z with named suits"));
        }
        let digits = || parts.iter().filter(|p| p.kind == b'1').map(|p| p.digit);
        let lo = digits().min().unwrap_or(1);
        let hi = digits().max().unwrap_or(1);
        let sliding = slide && digits().next().is_some();
        let starts = if sliding { 1..=9 - (hi - lo) } else { lo..=lo };
        let id = u8::try_from(self.patterns.len()).map_err(|_| "the card has more than 256 lines")?;
        self.patterns.push(pattern.to_string());
        let mut seen = HashSet::new();
        let before = self.hands();
        for [x, y, z] in [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]] {
            for start in starts.clone() {
                // Pairs and singles first, because they must take natural tiles; then by tile and size.
                let mut groups: Vec<(bool, usize, u8)> = parts
                    .iter()
                    .map(|p| {
                        let suit = match p.suit {
                            b'x' => x,
                            b'y' => y,
                            b'z' => z,
                            b'd' => 0,
                            b'b' => 1,
                            _ => 2,
                        };
                        let t = match p.kind {
                            b'1' => suit * 9 + (p.digit - lo + start) as usize - 1,
                            b'0' => 31,
                            b'D' => 31 + suit,
                            b'N' => 27,
                            b'E' => 28,
                            b'W' => 29,
                            b'S' => 30,
                            _ => FLOWER,
                        };
                        (p.n >= 3, t, p.n)
                    })
                    .collect();
                groups.sort();
                if groups.windows(2).any(|w| w[0] == w[1] && w[0].0) {
                    return Err(format!("'{pattern}' has the same group twice, which this engine can't track"));
                }
                let open: Vec<usize> = groups.iter().filter(|g| g.0).map(|g| g.1).collect();
                if open.windows(2).any(|w| w[0] == w[1]) {
                    return Err(format!("'{pattern}' has two groups of the same tile, which this engine can't track"));
                }
                if seen.insert(groups.clone()) {
                    self.add_hand(&groups, value, concealed, id);
                }
            }
        }
        if self.hands() == before {
            return Err(format!("'{pattern}' needs more of a tile than there are"));
        }
        Ok(())
    }

    fn add_hand(&mut self, groups: &[(bool, usize, u8)], value: u8, concealed: bool, id: u8) {
        let mut used: Rack = [0; KINDS];
        for &(soft, t, n) in groups {
            used[t] += n;
            // Too few of this tile exist. Jokers can make up a group, but not a pair.
            if !soft && used[t] > COPIES[t] {
                return;
            }
        }
        let mut used: Rack = [0; KINDS];
        let (mut uses, mut calls, mut twice) = (0u64, 0u64, false);
        let mut blocks = [0; STRIDE];
        for (&(soft, t, n), g) in groups.iter().zip(&mut blocks) {
            *g = self.block(t as u8, n, used[t]);
            used[t] += n;
            twice |= (uses >> t) & 1 == 1;
            uses |= 1 << t;
            if soft && !concealed {
                calls |= 1 << t;
            }
        }
        self.hand.push(Hand { blocks, len: groups.len() as u8, value, concealed, twice });
        self.pairs.push(!groups.iter().any(|g| g.0));
        self.pattern.push(id);
        self.uses.push(uses);
        self.needs_pair.push(groups.iter().filter(|g| g.2 == 2).fold(0, |m, g| m | 1 << g.1));
        self.calls.push(calls);
    }

    fn block(&mut self, t: u8, n: u8, prior: u8) -> u16 {
        let known = (0..self.tile.len()).find(|&i| (self.tile[i], self.size[i], self.prior[i]) == (t, n, prior));
        known.unwrap_or_else(|| {
            self.tile.push(t);
            self.size.push(n);
            self.prior.push(prior);
            self.soft.push(n >= 3);
            self.tile.len() - 1
        }) as u16
    }

    /// Could this hand contain an exposed group of `n` tiles `t`?
    #[inline]
    pub fn has(&self, h: usize, t: usize, n: u8) -> bool {
        self.blocks_of(h).iter().any(|&g| self.tile[g as usize] as usize == t && self.size[g as usize] == n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_practice_cards_expand_to_14_tile_hands() {
        for (text, lines) in [(CARD_A, 30), (CARD_B, 30), (CARD_C, 29)] {
            let c = Card::read(text).unwrap();
            assert_eq!(c.patterns.len(), lines);
            for h in 0..c.hands() {
                assert_eq!(c.blocks_of(h).iter().map(|&g| c.size[g as usize]).sum::<u8>(), 14);
            }
        }
        assert_eq!(Card::read(CARD_A).unwrap().hands(), 434);
    }

    #[test]
    fn bad_lines_are_refused() {
        for bad in [
            "25 - 222x",
            "25 - FFFF FFFF 222x 444y",
            "25 - 222 444x 666y 888y FF",
            "x - FF 2222x 4444y 6666z",
            "25",
            "",
            "0 - FF 222x 444x 666y 888y",
            "25 - 11d 11d 11d 11d 11d 11d 11d",
            "25 sc FF 222x 444x 666y 888y",
            "25 - 222d 2222d FFFF 888b",
            "25 - FF 222x 444d 666b 888c",
        ] {
            assert!(Card::read(bad).is_err(), "{bad}");
        }
    }
}
