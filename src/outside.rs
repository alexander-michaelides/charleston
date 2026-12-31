//! Lets any program take a seat, so that other people's bots can play here as they are.
//!
//! Write the player as `run:COMMAND`. The engine starts the command once per thread and sends it one line
//! of JSON per question; the program answers each with one line of text. It is only ever told what its
//! seat can see. Every question holds `ask`, `seat`, `rack`, `melds` (its own, then right, across, left),
//! `discards`, `passes` (what it sent and got in the Charleston so far) and `wall` (tiles left):
//!
//! | `ask` | extra | answer |
//! |---|---|---|
//! | `card` | `lines`, as in a card file; sent once, without the rest | anything |
//! | `deal` | sent once a game | anything |
//! | `pass` | `over`: right, across or left | three tiles, not jokers |
//! | `stop` | after the first three passes | `yes` ends the Charleston |
//! | `swap` | when an exposed joker could be had | tiles to trade for jokers, or nothing |
//! | `throw` | | a tile |
//! | `call` | `tile`, when it holds enough to call | the size of the group to expose, or 0 |
//!
//! Send each answer at once: many languages hold back output to a pipe until told to flush it, and the engine
//! would wait forever (in Python, `print(answer, flush=True)`). COMMAND is split at spaces, so no part of it
//! can contain one.
//!
//! The engine declares wins itself, and takes a call that would leave nothing to throw as a 0. An answer that breaks the rules stops the run.

use crate::card::Card;
use crate::game::Player;
use crate::tiles::{JOKER, KINDS, Rack, parse_tiles, tile_name};
use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

/// What a seat sent and got in one pass, and how many seats along it went.
#[derive(Clone, Copy)]
pub(crate) struct Pass {
    pub over: usize,
    pub sent: [usize; 3],
    pub got: [usize; 3],
}

/// What a program is told about the table.
pub(crate) struct View<'a> {
    pub p: &'a [Player],
    pub seat: usize,
    pub passes: &'a [Pass],
    /// Tiles everyone can see: thrown or exposed.
    pub table: &'a Rack,
    pub wall: usize,
}

pub(crate) struct Program {
    pub command: String,
    child: Child,
    to: ChildStdin,
    from: BufReader<ChildStdout>,
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn list(items: impl IntoIterator<Item = usize>) -> String {
    let names: Vec<String> = items.into_iter().map(|t| format!("\"{}\"", tile_name(t))).collect();
    format!("[{}]", names.join(","))
}

fn counted(rack: &Rack) -> impl Iterator<Item = usize> + '_ {
    (0..KINDS).flat_map(|t| (0..rack[t]).map(move |_| t))
}

impl View<'_> {
    fn json(&self, ask: &str, extra: &str) -> String {
        let mut thrown = *self.table;
        let mut melds = Vec::new();
        for k in 0..4 {
            let q = &self.p[(self.seat + k) % 4];
            let one = q.melds.iter().map(|m| {
                thrown[m.t] -= m.n - m.jokers;
                thrown[JOKER] -= m.jokers;
                list((0..m.n).map(|i| if i < m.n - m.jokers { m.t } else { JOKER }))
            });
            melds.push(format!("[{}]", one.collect::<Vec<_>>().join(",")));
        }
        let mut passes = String::new();
        for (i, p) in self.passes.iter().enumerate() {
            let comma = if i > 0 { "," } else { "" };
            let _ = write!(passes, "{comma}{{\"over\":\"{}\",\"sent\":{},\"got\":{}}}", way(p.over), list(p.sent), list(p.got));
        }
        format!(
            "{{\"ask\":\"{ask}\"{extra},\"seat\":{},\"rack\":{},\"melds\":[{}],\"discards\":{},\"passes\":[{passes}],\"wall\":{}}}",
            self.seat,
            list(counted(&self.p[self.seat].rack)),
            melds.join(","),
            list(counted(&thrown)),
            self.wall
        )
    }
}

fn way(over: usize) -> &'static str {
    ["right", "across", "left"][over - 1]
}

impl Program {
    pub fn start(command: &str, c: &Card) -> Program {
        let mut words = command.split_whitespace();
        let name = words.next().unwrap_or("");
        let mut child = Command::new(name)
            .args(words)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap_or_else(|e| panic!("can't start '{command}': {e}"));
        let to = child.stdin.take().expect("stdin is piped");
        let from = BufReader::new(child.stdout.take().expect("stdout is piped"));
        let mut out = Program { command: command.to_string(), child, to, from };
        let lines: Vec<String> = c.lines.iter().map(|l| format!("{l:?}")).collect();
        out.send(&format!("{{\"ask\":\"card\",\"lines\":[{}]}}", lines.join(",")));
        out
    }

    fn send(&mut self, line: &str) -> String {
        let mut answer = String::new();
        let sent = writeln!(self.to, "{line}").and_then(|_| self.from.read_line(&mut answer));
        if !matches!(sent, Ok(n) if n > 0) {
            panic!("'{}' stopped without answering {line}", self.command);
        }
        answer.trim().to_string()
    }

    /// Asks, and stops the run if `read` can't make a legal move of the answer.
    fn ask<T>(&mut self, v: &View, ask: &str, extra: &str, read: impl Fn(&str) -> Option<T>) -> T {
        let line = v.json(ask, extra);
        let answer = self.send(&line);
        read(&answer).unwrap_or_else(|| panic!("'{}' gave an illegal answer, '{answer}', to {line}", self.command))
    }

    pub fn deal(&mut self, v: &View) {
        self.ask(v, "deal", "", |_| Some(()))
    }

    pub fn pass(&mut self, v: &View, over: usize) -> [usize; 3] {
        let rack = &v.p[v.seat].rack;
        self.ask(v, "pass", &format!(",\"over\":\"{}\"", way(over)), |s| {
            let tiles = parse_tiles(s).ok().filter(|x| x[JOKER] == 0 && (0..KINDS).all(|t| x[t] <= rack[t]))?;
            counted(&tiles).collect::<Vec<_>>().try_into().ok()
        })
    }

    pub fn stop(&mut self, v: &View) -> bool {
        self.ask(v, "stop", "", |s| Some(s == "yes"))
    }

    /// How many of each tile to trade for jokers.
    pub fn swap(&mut self, v: &View) -> Rack {
        let held = &v.p[v.seat].rack;
        self.ask(v, "swap", "", |s| parse_tiles(s).ok().filter(|x| (0..KINDS).all(|t| x[t] <= held[t])))
    }

    pub fn throw(&mut self, v: &View) -> usize {
        let held = &v.p[v.seat].rack;
        self.ask(v, "throw", "", |s| {
            let tiles = parse_tiles(s).ok()?;
            let mut all = counted(&tiles);
            all.next().filter(|&t| all.next().is_none() && held[t] > 0)
        })
    }

    pub fn call(&mut self, v: &View, t: usize) -> u8 {
        let p = &v.p[v.seat];
        self.ask(v, "call", &format!(",\"tile\":\"{}\"", tile_name(t)), |s| {
            let n: u8 = s.parse().ok()?;
            let legal = n == 0 || (3..=6).contains(&n) && p.rack[t] + p.rack[JOKER] >= n - 1;
            // Exposing your last tiles without a win would leave nothing to throw.
            legal.then_some(if n > 0 && p.rack.iter().sum::<u8>() >= n { n } else { 0 })
        })
    }
}
