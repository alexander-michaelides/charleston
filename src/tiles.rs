//! Tiles and racks. A rack is a count of each of the 36 kinds.
//!
//! Kinds: 0-8 dots, 9-17 bams, 18-26 craks, 27-30 N E W S, 31 soap, 32 green, 33 red, 34 flower, 35 joker.

use crate::rng::Rng;

pub const KINDS: usize = 36;
pub const FLOWER: usize = 34;
pub const JOKER: usize = 35;
/// How many tiles there are in all.
pub const TILES: usize = 152;
pub type Rack = [u8; KINDS];
/// How many of each kind there are.
pub const COPIES: Rack = {
    let mut c = [4; KINDS];
    c[FLOWER] = 8;
    c[JOKER] = 8;
    c
};

const NAMES: [&str; 9] = ["N", "E", "W", "S", "DS", "DG", "DR", "F", "J"];

/// Reads tiles such as `1d 1d 5b N E DR F J` (DS soap, DG green, DR red).
pub fn parse_tiles(s: &str) -> Result<Rack, String> {
    let mut rack = [0; KINDS];
    for w in s.split_whitespace() {
        let t = match (NAMES.iter().position(|n| *n == w), w.as_bytes()) {
            (Some(i), _) => 27 + i,
            (None, [n @ b'1'..=b'9', s @ (b'd' | b'b' | b'c')]) => {
                let suit = [b'd', b'b', b'c'].iter().position(|x| x == s).unwrap();
                suit * 9 + (n - b'1') as usize
            }
            _ => return Err(format!("can't read tile '{w}'; write 3b, 7d, 1c, N, DS, F, J")),
        };
        rack[t] += 1;
        if rack[t] > COPIES[t] {
            return Err(format!("too many {w}"));
        }
    }
    Ok(rack)
}

/// The written name of a tile, as [`parse_tiles`] reads it.
pub fn tile_name(t: usize) -> String {
    if t < 27 { format!("{}{}", t % 9 + 1, ["d", "b", "c"][t / 9]) } else { NAMES[t - 27].to_string() }
}

/// Copies you can't see, given your rack and everything on the table.
#[inline]
pub fn unseen(rack: &Rack, table: &Rack) -> Rack {
    let mut out = COPIES;
    for t in 0..KINDS {
        out[t] = out[t].saturating_sub(rack[t] + table[t]);
    }
    out
}

/// A full, shuffled wall.
pub fn shuffled(r: &mut Rng) -> [u8; TILES] {
    let mut w = [0; TILES];
    let mut i = 0;
    for (t, &n) in COPIES.iter().enumerate() {
        for _ in 0..n {
            w[i] = t as u8;
            i += 1;
        }
    }
    r.shuffle(&mut w);
    w
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_are_152_tiles() {
        assert_eq!(COPIES.iter().map(|&n| n as usize).sum::<usize>(), TILES);
    }

    #[test]
    fn tiles_are_read_from_text() {
        let r = parse_tiles("1d 1d 9c N DR F J").unwrap();
        assert_eq!((r[0], r[26], r[27], r[33], r[FLOWER], r[JOKER]), (2, 1, 1, 1, 1, 1));
        for bad in ["5x", "0d", "5", "5b 5b 5b 5b 5b"] {
            assert!(parse_tiles(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn tile_names_read_back_as_the_same_tile() {
        for t in 0..KINDS {
            assert_eq!(parse_tiles(&tile_name(t)).unwrap()[t], 1);
        }
    }
}
