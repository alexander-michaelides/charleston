// What the players here share: answering the engine's questions (see src/outside.rs) and reading its card.
import { createInterface } from 'node:readline';

/** Answers each question with `bot[question.ask](question)`; no such method means an empty answer. */
export async function serve(bot) {
  for await (const line of createInterface({ input: process.stdin })) {
    const q = JSON.parse(line);
    if (q.ask === 'deal') seed(q.rack.join() + q.seat);
    if (q.rack) q.rack = inOrder(q);
    process.stdout.write(`${bot[q.ask]?.(q) ?? ''}\n`);
  }
}

// Chance that depends only on the deal, so that a run can be repeated.
let state = 1;
function seed(text) {
  state = 2166136261;
  for (const ch of text) state = Math.imul(state ^ ch.charCodeAt(0), 16777619) >>> 0;
}
export function random() {
  state = (state + 0x6d2b79f5) >>> 0;
  let x = Math.imul(state ^ (state >>> 15), state | 1);
  x ^= x + Math.imul(x ^ (x >>> 7), x | 61);
  return ((x ^ (x >>> 14)) >>> 0) / 2 ** 32;
}

// The engine lists a rack by kind. These bots break ties by the order tiles arrived in, so keep that.
const held = [];
function inOrder({ ask, seat, rack }) {
  if (ask === 'deal') {
    for (let i = rack.length - 1; i > 0; i--) {
      const j = Math.floor(random() * (i + 1));
      [rack[i], rack[j]] = [rack[j], rack[i]];
    }
    return (held[seat] = rack);
  }
  const now = [...rack];
  const kept = (held[seat] ?? []).filter((t) => {
    const i = now.indexOf(t);
    if (i >= 0) now.splice(i, 1);
    return i >= 0;
  });
  return (held[seat] = [...kept, ...now]);
}

/** A line such as `25 S FF 1111x DDDz` as its groups, for example `{ n: 4, ch: '1', suit: 'x' }`. */
export function readLine(line) {
  const [value, flags, ...words] = line.split(' ');
  const groups = words.flatMap((w) => {
    const suit = /[xyz]$/.test(w) ? w.at(-1) : null;
    return (suit ? w.slice(0, -1) : w).match(/(.)\1*/g).map((run) => ({ n: run.length, ch: run[0], suit }));
  });
  const ranks = groups.filter((g) => /[1-9]/.test(g.ch)).map((g) => +g.ch);
  const low = Math.min(...ranks);
  // The first numbers a sliding hand may start from.
  const starts = flags.includes('S') ? Array.from({ length: 9 - Math.max(...ranks) + low }, (_, i) => i + 1) : [low];
  const suits = [...new Set(groups.filter((g) => g.suit && g.ch !== '0').map((g) => g.suit))].sort();
  return { value: +value, concealed: flags.includes('C'), pattern: words.join(' '), groups, low, starts, suits };
}
