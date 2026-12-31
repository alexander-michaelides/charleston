use charleston::arena::{Foes, compare, duel};
use charleston::card::Card;
use charleston::eval::{Scan, Table};
use charleston::policy::Policy;
use charleston::stats::study;
use charleston::tiles::{KINDS, parse_tiles, tile_name, unseen};
use std::time::Instant;

const HELP: &str = "\
charleston: a fast American mahjong engine and bot

  charleston duel A B
      Two seats each, every deal played twice with the seats swapped.
  charleston luck A B
      The same with luck taken off, which settles the question in fewer deals but takes longer.
  charleston match HERO... [--foes A/B/C+D/E/F]
      Seats each hero at the same tables on the same walls. `gain` is measured against the first hero.
  charleston study HERO [--foes A/B/C+D/E/F]
      Follows one player and prints counts as JSON: odds by distance, dangerous throws, the Charleston.
  charleston advise \"1d 1d 5b 9c N DR F J ...\"
      Ranks every throw from a rack, as `expert` sees it.
  charleston bench
      Games per second.

  Options: --games N   --seed N   --card a|b|c|FILE   --threads N

  Players: beginner casual solid careful turtle gambler calculator race table expert seer
  Any other program: run:COMMAND, quoted, in a duel. See src/outside.rs for what it is asked.
  Tune one with name,key=value,... such as race,k=2,gamma=0.5
";

struct Args {
    words: Vec<String>,
    card: Card,
    foes: Vec<Foes>,
    games: Option<u64>,
    seed: u64,
    threads: usize,
}

fn read_foes(s: &str) -> Result<Vec<Foes>, String> {
    s.split('+')
        .map(|table| {
            let p = table.split('/').map(Policy::parse).collect::<Result<Vec<_>, _>>()?;
            p.try_into().map_err(|_| format!("a table needs three opponents, got '{table}'"))
        })
        .collect()
}

fn read_args() -> Result<Args, String> {
    let (mut words, mut card, mut foes) = (Vec::new(), "a".to_string(), "solid/solid/solid".to_string());
    let (mut games, mut seed) = (None, 1);
    let mut threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if !a.starts_with("--") {
            words.push(a);
            continue;
        }
        if a == "--help" {
            return Err(HELP.into());
        }
        let v = args.next().ok_or_else(|| format!("{a} needs a value"))?;
        let number = || v.parse::<u64>().map_err(|_| format!("{a} needs a whole number, got '{v}'"));
        match a.as_str() {
            "--card" => card = v,
            "--foes" => foes = v,
            "--games" => games = Some(number()?.max(1)),
            "--seed" => seed = number()?,
            "--threads" => threads = number()?.clamp(1, 1024) as usize,
            _ => return Err(format!("no option called {a}\n\n{HELP}")),
        }
    }
    Ok(Args { words, card: Card::load(&card)?, foes: read_foes(&foes)?, games, seed, threads })
}

fn pct(a: i64, b: i64) -> f64 {
    100.0 * a as f64 / b.max(1) as f64
}

/// How far away the rack is, then every throw, best first, with the outlook it leaves as a percentage of the best.
fn advise(c: &Card, rack: &str) -> Result<String, String> {
    let rack = parse_tiles(rack)?;
    let held: u8 = rack.iter().sum();
    if held != 14 {
        return Err(format!("a rack about to throw holds 14 tiles, got {held}"));
    }
    let tb = Table::new(Policy::expert());
    let mut s = Scan::new(c);
    let none = [0; KINDS];
    s.run(c, &tb, &rack, &unseen(&rack, &none), &none, &c.all);
    let u = s.throws(c, &tb, &rack);
    let mut order: Vec<usize> = (0..KINDS).filter(|&t| rack[t] > 0).collect();
    order.sort_by(|&a, &b| u[b].total_cmp(&u[a]));
    let top = u[order[0]].max(1e-12);
    let list: Vec<String> = order.iter().map(|&t| format!("{} {:.1}", tile_name(t), u[t] / top * 100.0)).collect();
    Ok(format!("{} away  {}", s.best, list.join("  ")))
}

fn run() -> Result<(), String> {
    let Args { words, card, foes, games, seed, threads } = read_args()?;
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    match words[..] {
        ["duel", a, b] => {
            let r = duel(&card, &Policy::parse(a)?, &Policy::parse(b)?, games.unwrap_or(10_000), seed, threads, false);
            let seats = r.deals as i64 * 4;
            println!(
                "{a} vs {b}: edge {:.2}±{:.2} a hand over {} deals, wins {:.2}% vs {:.2}%, threw the winner {:.2}% vs {:.2}%, wall {:.2}%",
                r.edge(),
                r.se(),
                r.deals,
                pct(r.wins[0], seats),
                pct(r.wins[1], seats),
                pct(r.fed[0], seats),
                pct(r.fed[1], seats),
                pct(r.walls, r.deals as i64 * 2)
            );
        }
        ["luck", a, b] => {
            let (x, y) = (Policy::parse(a)?, Policy::parse(b)?);
            if [&x, &y].iter().any(|p| p.program.is_some()) {
                return Err("luck asks every player about tiles that never came, which other programs can't be asked".into());
            }
            let r = duel(&card, &x, &y, games.unwrap_or(400).max(2), seed, threads, true);
            let (edge, se, cut) = r.adjusted_edge();
            println!(
                "{a} vs {b}: edge {:.2}±{:.2} as scored, {edge:.2}±{se:.2} with luck taken off, over {} deals (worth {cut:.1}x as many)",
                r.edge(),
                r.se(),
                r.deals
            );
        }
        ["match", ref names @ ..] if !names.is_empty() => {
            let heroes = names.iter().map(|n| Policy::parse(n)).collect::<Result<Vec<_>, _>>()?;
            println!("points±se\tgain±se\twin%\tfed%\twall%\tvalue\tplayer");
            for (t, name) in compare(&card, &heroes, &foes, games.unwrap_or(10_000), seed, threads).iter().zip(names) {
                println!(
                    "{:.2}±{:.2}\t{:.2}±{:.2}\t{:.2}\t{:.2}\t{:.2}\t{:.2}\t{name}",
                    t.points.mean(),
                    t.points.se(),
                    t.gain.mean(),
                    t.gain.se(),
                    pct(t.wins, t.points.n),
                    pct(t.fed, t.points.n),
                    pct(t.walls, t.points.n),
                    t.value as f64 / t.wins.max(1) as f64
                );
            }
        }
        ["study", hero] => {
            print!("{}", study(&card, &Policy::parse(hero)?, &foes, games.unwrap_or(10_000), seed, threads).to_json())
        }
        ["advise", ref racks @ ..] if !racks.is_empty() => {
            for rack in racks {
                println!("{}", advise(&card, rack)?);
            }
        }
        ["bench"] => {
            let p = Policy::named("solid").unwrap();
            let start = Instant::now();
            let n = compare(
                &card,
                std::slice::from_ref(&p),
                &[[p.clone(), p.clone(), p.clone()]],
                games.unwrap_or(40_000),
                seed,
                threads,
            )[0]
            .points
            .n;
            println!("{n} games, {:.0} per second", n as f64 / start.elapsed().as_secs_f64());
        }
        _ => return Err(HELP.into()),
    }
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
