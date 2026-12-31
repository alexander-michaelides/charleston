<p align="center"><img src="docs/banner.png" alt="ASCII art: five mahjong tiles tumble above the word Charleston in block letters. American mahjong engine and bot, written in Rust."></p>

<p align="center">
  <a href="https://www.rust-lang.org"><img src="https://img.shields.io/badge/Rust-1.85%2B-0c8062" alt="Rust 1.85 or later"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-0c8062" alt="MIT license"></a>
</p>

Charleston plays American mahjong: the Charleston, calls, joker swaps, concealed hands and payments. It comes with

- **a bot** that beat every other bot I ran it against,
- **an engine** that plays about 14,000 full games a second on a laptop (Apple M5, 10 cores),
- **a way to take the luck out of a score**, so you can tell who played better in far fewer hands.

It has no dependencies and needs no training. Give it a card and it plays.

## The bot against other bots

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/rivals-dark.svg">
  <img src="docs/rivals-light.svg" alt="Hands won by each seat: Charleston 31%, mahjong-tutor 8%; Charleston 34%, mahjongg-ai-engine 7%; Charleston 39%, mahjong-engine 5%">
</picture>

These are other people's open-source bots, running from their own source code. Two seats play Charleston and two play
the other bot. Every deal is played twice with the seats swapped, so neither side gets better tiles.

| Bot | Language | Each Charleston seat wins | Each of its seats wins | Charleston's lead, points a hand |
| --- | --- | ---: | ---: | ---: |
| [mahjong-tutor](https://github.com/JRAdams472/mahjong-tutor) | C# | 31.5% | 8.5% | 43.4 ± 0.8 |
| [mahjongg-ai-engine](https://github.com/72tefarie-art/mahjongg-ai-engine) | JavaScript | 34.0% | 6.9% | 50.3 ± 0.8 |
| [mahjong-engine](https://github.com/wn-mitch/mahjong-engine) | TypeScript | 39.0% | 5.1% | 63.0 ± 0.7 |

That is 4,000 deals each, half on each of two cards the bot was never tuned on. ± is one standard error.

**Is it a fair fight?** I tried to give each bot its best chance:

- `mahjongg-ai-engine` plays as the strongest of its three computer seats, and may change hands after the deal, which its
  own seats don't.
- `mahjong-engine` plays at full skill, with its random mistakes turned off.
- `mahjong-tutor` and `mahjong-engine` sometimes expose a group of the wrong size, which kills their own hand. Here they
  expose the size they need. Without these changes all three do worse (last five lines of
  [`results/rivals.txt`](results/rivals.txt)).
- They play my practice cards, not the card they were written for. `mahjong-tutor` and `mahjongg-ai-engine` recognize every
  hand on them. `mahjong-engine` skips those with five of one numbered tile (two on card B, one on card C), because
  of a limit in its own code. Taking those hands off the cards made no clear difference.
- `mahjongg-ai-engine` and `mahjong-engine` never swap for an exposed joker. That is how they were written.

I have not run it against [american-mahjong-ai](https://github.com/Palpa-inc/american-mahjong-ai), which uses trained
neural networks and is probably the strongest open-source bot. If you do, please open an issue.

## Try it

You need [Rust](https://rustup.rs) 1.85 or later.

```sh
git clone https://github.com/alexander-michaelides/charleston
cd charleston
cargo run --release -- duel expert solid
```

| Command | What it does |
| --- | --- |
| `duel A B` | Two seats each, every deal played twice with the seats swapped |
| `luck A B` | The same with the luck taken out |
| `advise "F F 1d 1d 1d J 2b ..."` | Ranks every tile you could throw from 14 |
| `match A B C --foes X/Y/Z` | Seats each player at the same tables on the same walls |
| `study A` | Counts how often hands are won from each distance, which throws are dangerous, and more, as JSON |
| `bench` | Games per second |

Add `--games N`, `--seed N`, `--threads N`, or `--card a|b|c|FILE` to use your own card. The files in
[`cards/`](cards) show the format.

## How the bot thinks

**It keeps many hands open.** Every hand on the card gets a cost for its missing tiles. A missing pair tile costs most,
because jokers can't help. The first missing tile of a group is cheap, because you can call it from anyone. Scarce tiles
cost more. A hand's weight is `exp(-k × cost)`, and the bot keeps the tiles that leave the largest total over all hands,
not just the closest one.

**It weighs risk in points.** It estimates its chance of winning, and what each opponent might be waiting for from their
exposed groups. Then it compares what a throw could win with what it could cost.

## What your habits cost

Take one good habit away from the bot, change nothing else, and see how many points a game it loses:

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/habits-dark.svg">
  <img src="docs/habits-light.svg" alt="Points lost per game: Never call, except to win 24.7; Pick a hand at the deal and stay with it 23.0; Don&#x27;t call until 2 tiles away 14.8; Never use a joker in a call 11.7; Throw a random tile 3% of the time 10.6; Never swap for an exposed joker 8.7; Ignore the discards 5.8; Always stop the second Charleston 0.9; Never play defense 0.5">
</picture>

40,000 games each on a card the bot was not tuned on, against a mix of weak and strong players. Standard errors are 0.6
or less, so the last two are too small to be sure of.

## Taking out the luck

Mahjong scores are mostly luck, so it takes thousands of hands to see who is better. The `luck` command looks at every
draw and compares the tile that came with every tile that could have come. The difference is luck, and it comes off the
score. Because the wall is shuffled, luck averages out to zero, so this doesn't favor anyone.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/luck-dark.svg">
  <img src="docs/luck-light.svg" alt="Points per hand ahead of a solid player: 1,000 deals, plain score 8.6 plus or minus 3.8; The same deals, luck removed 5.4 plus or minus 2.1; 40,000 deals, plain score 5.2 plus or minus 0.6">
</picture>

Between decent players it does the work of 2.2 to 3.3 times as many deals. Between beginners it hardly helps. Poker has done
this since [AIVAT](https://arxiv.org/abs/1612.06915); I don't know of another American mahjong program that does. It
needs to see all four hands and the wall, so it works on simulated or recorded games, not from your seat at a real table.

## The players

| Name | How it plays |
| --- | --- |
| `expert` | The bot |
| `seer` | `expert`, plus imagining the hidden tiles before close decisions. Slightly stronger (1.23 ± 0.42 points a hand, luck removed) and far slower |
| `table` | A simpler `expert` that follows at most five hands |
| `race` | `expert` before tuning |
| `solid` | Weighs all hands and counts tiles, but doesn't defend |
| `gambler` | Chases expensive hands |
| `calculator` | Plays out random futures before each throw |
| `careful`, `turtle` | Call late, and fold when others look close |
| `casual` | Goes for the closest hand and ignores the discards |
| `beginner` | Picks one hand, sticks to it and makes mistakes |

`expert` beats all the built-in players on both untuned cards. Its closest rival is `table`, which it leads by
3.70 and 0.68 points a hand. All results are in [`results/duels.txt`](results/duels.txt).

Change any setting in place, such as `expert,gamma=1,call=3`. They are listed in [`src/policy.rs`](src/policy.rs).

## Bring your own bot

Any program can take a seat. Charleston sends it one line of JSON per decision, showing only what its seat can see, and
reads back one line of text. Send each answer right away (in Python, `print(answer, flush=True)`), or the engine will
wait forever.

```sh
cargo run --release -- duel expert "run:python3 my_bot.py"
```

The questions and answers are described in [`src/outside.rs`](src/outside.rs), and [`rivals/`](rivals) has three examples.

To run those three yourself, install [Bun](https://bun.sh) and the .NET 10 SDK:

```sh
sh rivals/fetch.sh
cargo run --release -- duel expert "run:bun rivals/room.js" --games 200 --card b
```

## Limits

- It has only played other programs, never people.
- The cards are original practice cards in the style of a yearly card. The official card is copyrighted, so it isn't here.
- Lines with two groups of three or more of the same tile are rejected.
- Not simulated: the courtesy pass, blind passing, hot and cold wall rules, and penalties for mistaken calls.
- Payments: the thrower pays double and the others single. On a self-pick everyone pays double. Jokerless hands double,
  except singles and pairs.

## What's where

| Folder | |
| --- | --- |
| [`src/`](src) | The engine and the bot |
| [`cards/`](cards) | Practice cards: A for tuning, B and C for testing |
| [`rivals/`](rivals) | Scripts that download and seat the other bots |
| [`results/`](results) | The results behind this page, and `run.sh`, which reproduces them |
| [`docs/`](docs) | The pictures, and the scripts that draw them |

Run the tests with `cargo test --release`.

## Credits

The bots it was measured against are [mahjong-tutor](https://github.com/JRAdams472/mahjong-tutor) by Jason R. Adams,
[mahjongg-ai-engine](https://github.com/72tefarie-art/mahjongg-ai-engine) by Tsegereda Tefarie, and
[mahjong-engine](https://github.com/wn-mitch/mahjong-engine) by wn-mitch. All are MIT licensed. Their code is downloaded,
not included here.

Charleston is [MIT licensed](LICENSE).
