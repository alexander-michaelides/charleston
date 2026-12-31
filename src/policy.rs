//! What makes one computer player different from another.

#[derive(Clone, Debug)]
pub struct Policy {
    /// How sharply to prefer the closest hand: high commits to one, low stays open.
    pub k: f32,
    /// Weight on card value: 0 ignores points, 1 is proportional.
    pub beta: f32,
    /// What a missing tile costs: pair base, pair scarcity, group base, group scarcity,
    /// none left, each further tile a group is short, each group tile in a concealed hand.
    pub cost: [f32; 7],
    /// Ignores which tiles are already gone.
    pub blind: bool,
    /// Weight on the points a throw risks: 0 is no defence, 1 is what the payments say.
    pub gamma: f32,
    /// Chance of winning, fitted as a logistic curve on 1, x = ln u, the wall w, x * w, ln(w + 1), x * ln(w + 1).
    pub fit: [f32; 6],
    /// Calls only when at most this many tiles away.
    pub call_at: u8,
    /// Calls only if the outlook afterwards is at least this multiple of the one before.
    pub margin: f32,
    /// The most jokers to spend on one call.
    pub call_jokers: u8,
    /// Throws safe tiles when this far away and someone has two exposures (0 = never).
    pub defend: u8,
    /// Among throws nearly as good as the best (this fraction), picks the safest by eye (0 = off).
    pub tie: f32,
    /// Chance of a random mistake.
    pub noise: f32,
    /// Settles on one hand and stays there.
    pub sticky: bool,
    /// Stops the second Charleston when at most this many tiles away (0 = never).
    pub stop_at: u8,
    /// Futures to simulate for each of its best throws (0 = none).
    pub rollouts: usize,
    /// Trades tiles for exposed jokers: 0 never, 1 always, 2 unless it leaves the hand further away.
    pub swap: u8,
    /// Looks over the whole card on every one of this many looks, and at the hands within reach in between.
    pub every: u32,
    /// Looks only at its best few hands, as a person does (0 = all of them).
    pub keep: usize,
    /// Counts scarcity the way a person can: only "one left" (full) and "two left" (half) matter.
    pub rough: bool,
    /// Another program's command, if that makes the decisions; see [`crate::outside`].
    pub program: Option<String>,

    // Search: see `search.rs`.
    /// Hidden deals to imagine for every close decision (0 = no search). Needs gamma above 0.
    pub worlds: u32,
    /// Draws to play on in each imagined deal before judging the position; 99 plays to the end.
    pub ahead: usize,
    /// The most throws to compare.
    pub wide: usize,
    /// Only throws the formula puts within this many points of its favourite are compared.
    pub gap: f32,
    /// How many imagined deals the formula's own opinion counts for.
    pub trust: f32,
    /// Drops a choice once it is this many standard errors behind.
    pub sure: f32,
    /// Imagined opponents improve a random rack, three tiles at a time, this many times before their first turn...
    pub settle: f32,
    /// ...and this many more for each turn they have had.
    pub learn: f32,
}

const PLAIN: [f32; 7] = [1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0];

impl Default for Policy {
    fn default() -> Policy {
        Policy {
            k: 1.6,
            beta: 0.0,
            cost: [1.0, 1.2, 0.8, 0.5, 1.8, 0.0, 0.0],
            blind: false,
            gamma: 0.0,
            fit: [-1.52737, 0.75378, 0.00256, -0.00367, 0.70343, -0.00907],
            call_at: 9,
            margin: 0.0,
            call_jokers: 9,
            defend: 0,
            tie: 0.0,
            noise: 0.0,
            sticky: false,
            stop_at: 0,
            rollouts: 0,
            swap: 2,
            every: 3,
            keep: 0,
            rough: false,
            program: None,
            worlds: 0,
            ahead: 0,
            wide: 4,
            gap: 12.0,
            trust: 2.0,
            sure: 2.0,
            settle: 2.7,
            learn: 0.16,
        }
    }
}

/// Every named player.
pub const NAMES: [&str; 11] =
    ["beginner", "casual", "solid", "careful", "turtle", "gambler", "calculator", "race", "table", "expert", "seer"];

/// The range each setting is allowed. Wider ones would overflow the packed costs or mean nothing.
fn range(key: &str) -> Option<(f32, f32)> {
    Some(match key {
        "k" => (0.5, 8.0),
        "beta" => (0.0, 4.0),
        "gamma" | "margin" => (0.0, 100.0),
        "tie" | "noise" | "sticky" | "blind" | "rough" => (0.0, 1.0),
        "call" | "calljokers" | "defend" | "stop" | "ahead" => (0.0, 99.0),
        "swap" => (0.0, 2.0),
        "every" | "wide" => (1.0, 1000.0),
        "keep" | "rollouts" | "worlds" | "trust" => (0.0, 1e6),
        "gap" | "sure" | "settle" | "learn" => (0.0, 1000.0),
        "c0" | "c1" | "c2" | "c3" | "c4" | "c5" | "c6" => (0.0, 4.0),
        "f0" | "f1" | "f2" | "f3" | "f4" | "f5" => (-100.0, 100.0),
        _ => return None,
    })
}

impl Policy {
    /// `expert` is the bot: the tuned strategy.
    pub fn expert() -> Policy {
        Policy { k: 1.5, cost: [1.15, 1.0, 0.3, 1.0, 1.9, 0.7, 0.7], gamma: 0.55, margin: 1.1, stop_at: 3, ..Policy::default() }
    }

    pub fn named(name: &str) -> Option<Policy> {
        let d = Policy::default();
        Some(match name {
            "beginner" => Policy { k: 6.0, cost: PLAIN, blind: true, noise: 0.15, sticky: true, ..d },
            "casual" => Policy { k: 3.0, cost: PLAIN, blind: true, noise: 0.04, ..d },
            "solid" => Policy { call_at: 4, ..d },
            "careful" => Policy { call_at: 3, defend: 3, ..d },
            "turtle" => Policy { call_at: 2, defend: 2, ..d },
            "gambler" => Policy { beta: 2.0, ..d },
            "calculator" => Policy { beta: 1.0, call_at: 4, defend: 4, rollouts: 40, ..d },
            "race" => Policy { gamma: 1.0, margin: 1.0, ..d },
            "expert" => Policy::expert(),
            "table" => Policy {
                k: 1.5,
                cost: [1.5, 0.0, 0.5, 0.5, 2.0, 0.5, 0.5],
                rough: true,
                keep: 5,
                margin: 1.0,
                stop_at: 3,
                tie: 0.9,
                ..d
            },
            "seer" => Policy { worlds: 32, ..Policy::expert() },
            _ => return None,
        })
    }

    /// Reads `name` or `name,key=value,...`, for example `race,k=2,c0=1.2`.
    ///
    /// `run:COMMAND` is a player that another program decides for.
    pub fn parse(s: &str) -> Result<Policy, String> {
        if let Some(command) = s.strip_prefix("run:") {
            let blank = command.trim().is_empty();
            let p = Policy { k: 6.0, cost: PLAIN, program: Some(command.into()), ..Policy::default() };
            return if blank { Err("run: needs a command".into()) } else { Ok(p) };
        }
        let mut f = s.split(',');
        let name = f.next().unwrap_or("");
        let mut p = Policy::named(name).ok_or_else(|| format!("no player called '{name}'; try {}", NAMES.join(", ")))?;
        for kv in f {
            let (key, value) = kv.split_once('=').ok_or_else(|| format!("expected key=value, got '{kv}'"))?;
            let x: f32 = value.parse().map_err(|_| format!("bad number in '{kv}'"))?;
            let (low, high) = range(key).ok_or_else(|| format!("no setting called '{key}'"))?;
            if !(low..=high).contains(&x) {
                return Err(format!("'{key}' goes from {low} to {high}, got '{value}'"));
            }
            match key {
                "k" => p.k = x,
                "beta" => p.beta = x,
                "gamma" => p.gamma = x,
                "margin" => p.margin = x,
                "call" => p.call_at = x as u8,
                "calljokers" => p.call_jokers = x as u8,
                "defend" => p.defend = x as u8,
                "tie" => p.tie = x,
                "noise" => p.noise = x,
                "stop" => p.stop_at = x as u8,
                "rollouts" => p.rollouts = x as usize,
                "swap" => p.swap = x as u8,
                "every" => p.every = x as u32,
                "sticky" => p.sticky = x != 0.0,
                "blind" => p.blind = x != 0.0,
                "keep" => p.keep = x as usize,
                "rough" => p.rough = x != 0.0,
                "worlds" => p.worlds = x as u32,
                "ahead" => p.ahead = x as usize,
                "wide" => p.wide = x as usize,
                "gap" => p.gap = x,
                "trust" => p.trust = x,
                "sure" => p.sure = x,
                "settle" => p.settle = x,
                "learn" => p.learn = x,
                _ => {
                    let i = (key.as_bytes()[1] - b'0') as usize;
                    if key.starts_with('c') { p.cost[i] = x } else { p.fit[i] = x }
                }
            }
        }
        // Weighing risk in points replaces the simpler kinds of defence, so asking for both is a mistake.
        if p.gamma > 0.0 && (p.defend > 0 || p.tie > 0.0 || p.rollouts > 0) {
            return Err(format!("'{s}' mixes gamma with defend, tie or rollouts; set gamma=0 to use those"));
        }
        if p.worlds > 0 && p.gamma <= 0.0 {
            return Err(format!("'{s}' needs gamma above 0 to use worlds"));
        }
        if p.k.is_nan() || p.k <= 0.0 {
            return Err(format!("'{s}' needs k above 0"));
        }
        Ok(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn players_are_read_from_text() {
        let p = Policy::parse("race,k=2,c0=1.5").unwrap();
        assert_eq!((p.k, p.cost[0], p.gamma), (2.0, 1.5, 1.0));
        for name in NAMES {
            assert!(Policy::parse(name).is_ok(), "{name}");
        }
        for bad in [
            "nobody",
            "race,zz=1",
            "race,k",
            "race,c9=1",
            "race,c=1",
            "race,defend=3",
            "solid,worlds=8",
            "race,k=0",
            "solid,k=30",
            "expert,c0=-1",
            "expert,gamma=nan",
            "seer,settle=1e30",
            "run:",
        ] {
            assert!(Policy::parse(bad).is_err(), "{bad}");
        }
        assert!(Policy::parse("race,gamma=0,defend=3").is_ok());
    }
}
