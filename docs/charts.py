"""Draws the README's charts from results/, in light and dark: python3 docs/charts.py"""
import re
from html import escape
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
THEMES = {
    "light": dict(ink="#1f2328", soft="#59636e", line="#d1d9e0", bot="#0c8062", other="#a3acb5", back="#ffffff"),
    "dark": dict(ink="#f0f6fc", soft="#9198a1", line="#3d444d", bot="#1fa37f", other="#656c76", back="#0d1117"),
}
W = 820
FONT = "-apple-system, BlinkMacSystemFont, 'Segoe UI', Helvetica, Arial, sans-serif"


def text(x, y, s, fill, size=15, weight=400, anchor="start"):
    return f'<text x="{x:.1f}" y="{y:.1f}" fill="{fill}" font-size="{size}" font-weight="{weight}" text-anchor="{anchor}">{escape(s)}</text>'


def bar(x, y, w, h, fill):
    """Square at the baseline, rounded at the end."""
    r = min(4, w)
    return f'<path d="M{x} {y}h{w - r:.1f}a{r} {r} 0 0 1 {r} {r}v{h - 2 * r}a{r} {r} 0 0 1 {-r} {r}h{-(w - r):.1f}z" fill="{fill}"/>'


def save(name, height, draw, label):
    for theme, c in THEMES.items():
        body = "".join(draw(c))
        svg = f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {height}" width="{W}" height="{height}" role="img" aria-label="{escape(label)}" font-family="{FONT}">{body}</svg>\n'
        (ROOT / "docs" / f"{name}-{theme}.svg").write_text(svg)


def lines(name):
    return (ROOT / "results" / name).read_text().strip().split("\n")


def rivals():
    wins = {}
    for line in lines("rivals.txt")[:6]:
        who = re.search(r"coach|room|tutor", line)[0]
        wins.setdefault(who, []).append([float(x) for x in re.search(r"wins ([\d.]+)% vs ([\d.]+)%", line).groups()])
    names = [("tutor", "mahjong-tutor"), ("coach", "mahjongg-ai-engine"), ("room", "mahjong-engine")]
    rows = [(name, *(sum(col) / len(col) for col in zip(*wins[key]))) for key, name in names]
    left, scale = 190, (W - 190 - 70) / 45

    def draw(c):
        yield text(0, 20, "Hands won by each seat", c["ink"], 18, 600)
        yield f'<circle cx="6" cy="43" r="6" fill="{c["bot"]}"/>' + text(18, 48, "Charleston", c["soft"])
        yield f'<circle cx="116" cy="43" r="6" fill="{c["other"]}"/>' + text(128, 48, "The other bot", c["soft"])
        for i, (name, ours, theirs) in enumerate(rows):
            y = 72 + i * 66
            yield text(left - 14, y + 26, name, c["ink"], 15, 400, "end")
            for k, (v, fill) in enumerate([(ours, c["bot"]), (theirs, c["other"])]):
                yield bar(left, y + k * 22, v * scale, 20, fill)
                yield text(left + v * scale + 8, y + k * 22 + 15, f"{v:.0f}%", c["ink"], 15, 600 if k == 0 else 400)
        yield f'<path d="M{left} 66V{72 + 3 * 66 - 18}" stroke="{c["line"]}"/>'

    save("rivals", 262, draw, "Hands won by each seat: " + "; ".join(f"Charleston {a:.0f}%, {n} {b:.0f}%" for n, a, b in rows))


def habits():
    cost = {}
    for line in lines("habits.txt")[1:]:
        f = line.split("\t")
        cost[f[-1]] = -float(f[1].split("±")[0])
    names = [
        ("call=0", "Never call, except to win"),
        ("sticky=1", "Pick a hand at the deal and stay with it"),
        ("call=2", "Don't call until 2 tiles away"),
        ("calljokers=0", "Never use a joker in a call"),
        ("noise=0.03", "Throw a random tile 3% of the time"),
        ("swap=0", "Never swap for an exposed joker"),
        ("blind=1", "Ignore the discards"),
        ("stop=9", "Always stop the second Charleston"),
        ("gamma=0", "Never play defense"),
    ]
    rows = sorted(((n, cost["expert," + k]) for k, n in names), key=lambda r: -r[1])
    left, scale = 310, (W - 310 - 60) / max(v for _, v in rows)

    def draw(c):
        yield text(0, 20, "Points lost per game by one habit", c["ink"], 18, 600)
        for i, (name, v) in enumerate(rows):
            y = 42 + i * 32
            yield text(left - 14, y + 15, name, c["ink"], 15, 400, "end")
            yield bar(left, y, v * scale, 20, c["bot"])
            yield text(left + v * scale + 8, y + 15, f"{v:.1f}", c["ink"])
        yield f'<path d="M{left} 36V{42 + len(rows) * 32 - 6}" stroke="{c["line"]}"/>'

    save("habits", 46 + len(rows) * 32, draw, "Points lost per game: " + "; ".join(f"{n} {v:.1f}" for n, v in rows))


def luck():
    plain, both = lines("luck.txt")[:2]
    num = r"(-?[\d.]+)±([\d.]+)"
    truth = re.search(f"edge {num}", plain).groups()
    raw = re.search(f"edge {num} as scored", both).groups()
    fair = re.search(f"{num} with luck taken off", both).groups()
    rows = [("1,000 deals, plain score", raw), ("The same deals, luck removed", fair), ("40,000 deals, plain score", truth)]
    rows = [(n, float(m), 1.96 * float(s)) for n, (m, s) in rows]
    low = min(0, min(m - e for _, m, e in rows))
    high = max(m + e for _, m, e in rows)
    left, scale = 240, (W - 240 - 30) / (high - low)
    at = lambda v: left + (v - low) * scale

    def draw(c):
        yield text(0, 20, "How far ahead is Charleston of a solid player?", c["ink"], 18, 600)
        yield text(0, 43, "Points per hand. Lines show the 95% range.", c["soft"])
        for v in range(int(low // 2 * 2), int(high) + 1, 2):
            if v >= low:
                yield f'<path d="M{at(v):.1f} 62V170" stroke="{c["line"]}"/>' + text(at(v), 190, str(v), c["soft"], 13, 400, "middle")
        for i, (name, m, e) in enumerate(rows):
            y = 80 + i * 36
            fill = c["bot"] if i == 1 else c["other"]
            yield text(left - 14, y + 5, name, c["ink"], 15, 600 if i == 1 else 400, "end")
            yield f'<path d="M{at(m - e):.1f} {y}H{at(m + e):.1f}" stroke="{fill}" stroke-width="4" stroke-linecap="round"/>'
            yield f'<circle cx="{at(m):.1f}" cy="{y}" r="7" fill="{fill}" stroke="{c["back"]}" stroke-width="2"/>'

    save("luck", 200, draw, "Points per hand ahead of a solid player: " + "; ".join(f"{n} {m:.1f} plus or minus {e:.1f}" for n, m, e in rows))


if __name__ == "__main__":
    rivals()
    habits()
    luck()
