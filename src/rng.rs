//! SplitMix64: small, fast, and the same on every machine.

#[derive(Clone)]
pub struct Rng(u64);

/// Scrambles a number so that neighbours look unrelated.
pub fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed)
    }

    #[inline]
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        mix(self.0)
    }

    /// A number below `n`, each equally likely.
    #[inline]
    pub fn below(&mut self, n: usize) -> usize {
        let n = n as u64;
        let skip = n.wrapping_neg() % n;
        loop {
            let x = self.next_u64();
            if x >= skip {
                return (x % n) as usize;
            }
        }
    }

    /// A number in `[0, 1)`.
    #[inline]
    pub fn unit(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u32 << 24) as f32
    }

    pub fn shuffle<T>(&mut self, xs: &mut [T]) {
        for i in (1..xs.len()).rev() {
            xs.swap(i, self.below(i + 1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_published_generator() {
        let mut r = Rng::new(5);
        assert_eq!([r.next_u64(), r.next_u64()], [7134611160154358618, 13877614986023876344]);
    }

    #[test]
    fn shuffling_keeps_every_item() {
        let mut v: Vec<u8> = (0..100).collect();
        Rng::new(1).shuffle(&mut v);
        assert_ne!(v[..10], [0, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
        v.sort();
        assert!(v.iter().enumerate().all(|(i, &x)| i == x as usize));
    }
}
