#!/bin/sh
# Reproduces the figures in the README, except speed (use `bench`): sh results/run.sh [rivals|duels|seer|luck|habits|study]...
# Run it from the project folder. The same code, seeds and computer give the same results.
set -e
cargo build --release --quiet
bin=target/release/charleston
out=results
mixed=beginner/beginner/casual+casual/casual/solid+solid/solid/careful+turtle/gambler/solid+beginner/careful/race

label() { printf 'card %s: ' $card; }

# The bot against other projects' bots, run from their own source: sh rivals/fetch.sh first.
rivals() {
  if [ ! -x rivals/tutor/out/tutor ]; then echo "skipping rivals: run sh rivals/fetch.sh first" >&2; return 0; fi
  for card in b c; do
    label; $bin duel expert "run:bun rivals/coach.js" --games 2000 --seed 2027 --card $card
    label; $bin duel expert "run:bun rivals/room.js" --games 2000 --seed 2027 --card $card
    label; $bin duel expert "run:rivals/tutor/out/tutor" --games 2000 --seed 2027 --card $card
  done > $out/rivals.txt
  # Without the settings and help that make them stronger; see each file.
  {
    label; $bin duel expert "run:bun rivals/coach.js 0.15 locked" --games 2000 --seed 2027 --card c
    label; $bin duel expert "run:bun rivals/coach.js 0.72 locked" --games 1000 --seed 2027 --card c
    label; $bin duel expert "run:bun rivals/room.js default" --games 1000 --seed 2027 --card c
    label; $bin duel expert "run:bun rivals/room.js literal" --games 1000 --seed 2027 --card c
    label; $bin duel expert "run:rivals/tutor/out/tutor literal" --games 1000 --seed 2027 --card c
  } >> $out/rivals.txt
}

# The bot against every other player here, on the two cards that were never used for tuning.
duels() {
  for card in b c; do
    for foe in beginner casual solid careful turtle gambler race table; do
      label; $bin duel expert $foe --games 40000 --seed 2027 --card $card
    done
    # Slow: it plays out thousands of futures per turn.
    label; $bin duel expert calculator --games 3000 --seed 2027 --card $card
  done > $out/duels.txt
}

# What imagining hidden deals adds.
seer() { $bin luck seer expert --games 6000 --seed 2027 --card c > $out/seer.txt; }

# Does taking luck off give the same answers with less noise?
luck() {
  for pair in "expert solid" "expert gambler" "expert careful" "solid casual" "table turtle" "beginner casual"; do
    $bin duel $pair --games 40000 --seed 99 --card c
    $bin luck $pair --games 1000 --seed 77 --card c
  done > $out/luck.txt
}

habits() {
  $bin match expert expert,call=0 expert,call=2 expert,call=3 expert,calljokers=0 expert,calljokers=1 expert,keep=1 expert,keep=3 \
    expert,sticky=1 expert,c0=0.5 expert,blind=1 expert,beta=1 expert,stop=0 expert,stop=9 expert,gamma=0 expert,gamma=1 expert,gamma=2 \
    expert,gamma=0,defend=3 expert,swap=0 expert,swap=1 expert,noise=0.03 --foes $mixed --games 40000 --seed 2027 --card b > $out/habits.txt
}

study() { $bin study expert --foes $mixed --games 100000 --seed 616 --card a > $out/study.json; }

if [ $# -eq 0 ]; then set -- rivals duels seer luck habits study; fi
for part in "$@"; do $part; done
