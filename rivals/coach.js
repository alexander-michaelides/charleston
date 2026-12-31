// Seats the computer player of 72tefarie-art/mahjongg-ai-engine (MIT, (c) 2026 Tsegereda Tefarie).
// Loads the game logic from its web page unchanged and swaps in the engine's card.
//   coach.js [CHANCE] [locked]   CHANCE of making a call it could make: its three seats use 0.72, 0.45 and
//                                0.15, and the last of them plays best.
//                                `locked` sticks to the hand it liked at the deal, as those seats do. Left
//                                out, it is free to change hands, which makes it stronger.
import { readFileSync } from 'node:fs';
import { random, readLine, serve } from './table.js';

const chance = +(process.argv[2] ?? 0.15);
const free = process.argv[3] !== 'locked';
const page = readFileSync(new URL('./src/mahjongg-ai-engine/index.html', import.meta.url), 'utf8');
const [from, to] = ['const SUIT_META = {', '// 5. GAME STATE & CORE ENGINE'].map((mark) => page.indexOf(mark));
if (from < 0 || to < from) throw new Error('the page is not the version this was written for');
const seats = [0, 1, 2, 3].map(() => ({ hand: [], exposures: [], aiTargetUid: null }));
const game = { discards: [], seats };
const its = new Function('gameState', 'playerStats', `${page.slice(from, to)}
  return { HANDS_2026, CONCRETE_HANDS, expandAllConcreteHands, makeTile, getBestHandsForSeat, computeDiscardRecommendations, checkSeatCanCallDiscard };`)(
  game, { round1TierUnlocked: 1 });

const SUITS = { d: 'DOT', b: 'BAM', c: 'CRAK' };
const HONORS = { N: 'WIND_N', E: 'WIND_E', W: 'WIND_W', S: 'WIND_S', DS: 'DRAGON_B', DG: 'DRAGON_G', DR: 'DRAGON_R', F: 'FLOWER', J: 'JOKER' };
const code = (t) => HONORS[t] ?? `${t[0]}_${SUITS[t[1]]}`;
const back = Object.fromEntries(Object.entries(HONORS).map(([a, b]) => [b, a]));
const name = (t) => back[t.code] ?? t.rank + Object.keys(SUITS).find((s) => SUITS[s] === t.suit);
let id = 0;
const tile = (t) => its.makeTile(code(t), id++);

// It treats seat 0 as the human, so play from seat 1.
function sit(q) {
  const seat = seats[1];
  seat.hand = q.rack.map(tile);
  seat.exposures = q.melds[0].map((m) => ({ code: code(m.find((t) => t !== 'J')), tiles: m.map(tile) }));
  game.discards = q.discards.map((t) => ({ tile: tile(t) }));
  seat.aiTargetUid = free ? null : target[q.seat];
}
const target = [];

serve({
  card({ lines }) {
    const hands = lines.map(readLine).flatMap((h, line) =>
      h.starts.map((start) => ({
        id: `${line}@${start}`, section: '', points: h.value, concealed: h.concealed, patternText: h.pattern, note: '', suitCount: h.suits.length,
        groups: h.groups.map(({ n, ch, suit }) => {
          const fixed = ch === '0' ? 'DRAGON_B' : ch === 'F' ? 'FLOWER' : `WIND_${ch}`;
          const what = !suit || ch === '0' ? fixed : ch === 'D' ? 'MATCH_DRAGON' : +ch - h.low + start;
          return { kind: '', count: n, suitSlot: suit && ch !== '0' ? h.suits.indexOf(suit) + 1 : 0, rankOrCode: what, jokerAllowed: n >= 3 };
        }),
      })));
    its.HANDS_2026.splice(0, Infinity, ...hands);
    its.CONCRETE_HANDS.splice(0, Infinity, ...its.expandAllConcreteHands());
    // Its favourites are three different lines of the card.
    for (const h of its.CONCRETE_HANDS) h.baseId = h.baseId.split('@')[0];
  },
  deal(q) {
    target[q.seat] = null;
    sit(q);
    target[q.seat] = its.getBestHandsForSeat(1, 1)[0]?.concrete.uid ?? null;
  },
  pass(q) {
    sit(q);
    const drops = its.computeDiscardRecommendations(1).rankedDrops.map((r) => r.tile);
    // With every hand out of reach it ranks nothing, so go in rack order.
    return (drops.length ? drops : seats[1].hand).filter((t) => !t.isJoker).slice(0, 3).map(name).join(' ');
  },
  throw(q) {
    sit(q);
    return name(its.computeDiscardRecommendations(1).bestDrop);
  },
  call(q) {
    sit(q);
    const calls = its.checkSeatCanCallDiscard(1, tile(q.tile));
    return calls.length > 0 && random() < chance ? calls[0].count : 0;
  },
});
