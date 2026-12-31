// Seats the bot of wn-mitch/mahjong-engine (MIT, (c) 2026 its authors), run from its own source. Needs Bun.
//   room.js [default|literal]   It plays at full skill, without its random mistakes. `default` uses the
//                               settings of its own game. `literal` exposes exactly the group it names.
import { botAgent } from './src/mahjong-engine/src/lib/engine/game/agent.ts';
import { DEFAULT_BOT_PROFILE } from './src/mahjong-engine/src/lib/engine/game/types.ts';
import { tileEquals } from './src/mahjong-engine/src/lib/engine/tiles.ts';
import { HANDS } from './src/mahjong-engine/src/lib/rulesets/nmjl-2026/hands.ts';
import { nmjl2026 } from './src/mahjong-engine/src/lib/rulesets/nmjl-2026/index.ts';
import { random, readLine, serve } from './table.js';

const BEST = { skill: 1, discardRandomness: 0, callAggression: 1, charlestonAggression: 1 };
const profile = process.argv[2] === 'default' ? DEFAULT_BOT_PROFILE : BEST;
const literal = process.argv[2] === 'literal';
const agent = botAgent(nmjl2026);

const SUITS = { d: 'dot', b: 'bamboo', c: 'crack' };
const DRAGONS = { DS: 'white', DG: 'green', DR: 'red' };
function tile(t) {
  if (t === 'J') return { kind: 'joker' };
  if (t === 'F') return { kind: 'flower' };
  if (DRAGONS[t]) return { kind: 'dragon', dragon: DRAGONS[t] };
  return t.length === 1 ? { kind: 'wind', wind: t } : { kind: 'number', suit: SUITS[t[1]], rank: +t[0] };
}
const key = (o, value) => Object.keys(o).find((k) => o[k] === value);
function name(t) {
  if (t.kind === 'number') return t.rank + key(SUITS, t.suit);
  return { joker: 'J', flower: 'F', wind: t.wind, dragon: key(DRAGONS, t.dragon) }[t.kind];
}

function view(q) {
  const [self, right, across, left] = q.melds.map((melds, i) =>
    melds.map((m) => ({ owner: ['self', 'right', 'across', 'left'][i], tiles: m.map(tile) })));
  return {
    phase: q.ask === 'pass' ? 'charleston' : 'play',
    self: { hand: q.rack.map(tile), exposures: self },
    opponents: { left, across, right },
    discards: q.discards.map(tile),
    charleston: { passes: q.passes.map((p) => ({ direction: p.over, sentTiles: p.sent.map(tile), receivedTiles: p.got.map(tile) })) },
  };
}

serve({
  card({ lines }) {
    const VARS = { x: 'A', y: 'B', z: 'C' };
    const hands = lines.map(readLine).map((h, i) => ({
      id: `${i}`, section: '2026', rulesetId: 'nmjl-2026', pattern: h.pattern, description: h.pattern, suitConstraint: '', value: h.value, concealed: h.concealed,
      groups: h.groups.map(({ n, ch, suit }) => ({
        kind: ['single', 'pair', 'pung', 'kong', 'quint', 'sextet'][n - 1],
        tile: ch === 'F' ? { kind: 'flower' }
          : ch === '0' ? { kind: 'dragon', dragon: 'white' }
          : !suit ? { kind: 'wind', wind: ch }
          : ch === 'D' ? { kind: 'dragonMatch', suit: VARS[suit], relation: 'same' }
          : h.starts.length > 1 ? { kind: 'numVar', suit: VARS[suit], numVar: 'X', offset: +ch - h.low }
          : { kind: 'num', suit: VARS[suit], rank: +ch },
      })),
      constraints: { suitVars: h.suits.map((s) => VARS[s]), distinctSuits: [h.suits.length], numberDomains: { X: h.starts } },
    }));
    HANDS.splice(0, Infinity, ...hands);
  },
  pass: (q) => agent.chooseCharlestonPass(view(q), q.over, profile, random).map(name).join(' '),
  throw: (q) => name(agent.chooseDiscard(view(q), profile, random)),
  call(q) {
    const v = view(q);
    const t = tile(q.tile);
    const { kind } = agent.chooseClaim(v, t, profile, random);
    if (kind !== 'pung' && kind !== 'kong') return 0;
    if (literal) return kind === 'pung' ? 3 : 4;
    // It always exposes three, or four without jokers, even when its hand needs another size and dies of it.
    // Expose what the hand it is going for needs instead, or nothing if that is a pair.
    const best = nmjl2026.evaluateTargets({ ...v, self: { ...v.self, hand: [...v.self.hand, t] } })[0];
    const sizes = Map.groupBy(best.patternSlots.filter((s) => tileEquals(s.tile, t)), (s) => s.groupIndex);
    const shown = q.melds[0].filter((m) => m.includes(q.tile)).map((m) => m.length);
    const have = q.rack.filter((x) => x === q.tile || x === 'J').length;
    return [...sizes.values()].map((s) => s.length).find((n) => n >= 3 && n - 1 <= have && !shown.includes(n)) ?? 0;
  },
});
