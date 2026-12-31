// Seats the Expert bot of JRAdams472/mahjong-tutor (MIT, (c) 2026 Jason R. Adams), called from its own source.
// Answers the engine's questions; see src/outside.rs.
//   tutor [literal]   Its bot always exposes the largest group it can, even when its hand needs another size
//                     and dies of it. Unless `literal`, expose the size that its own matcher likes best.
using System.Text.Json;
using System.Text.RegularExpressions;
using MahjongTutor.Core.Bots;
using MahjongTutor.Core.Card;
using MahjongTutor.Core.Rules;
using MahjongTutor.Core.Tiles;

var literal = args.Contains("literal");
var card = new MahjongCard { Year = 0, Name = "" };
while (Console.ReadLine() is { } line)
{
    var q = JsonDocument.Parse(line).RootElement;
    var ask = q.GetProperty("ask").GetString();
    if (ask == "card")
    {
        var hands = q.GetProperty("lines").EnumerateArray().Select((l, i) => Hand(l.GetString()!, i)).ToList();
        card = new() { Year = 0, Name = "", Categories = [new() { Name = "", Hands = hands }] };
        Console.WriteLine();
        continue;
    }
    var s = Table(q);
    Console.WriteLine(ask switch
    {
        // Its own order of what to let go, without the jokers that can't be passed.
        "pass" => string.Join(' ', BotBrain.PickDiscards(s, 0, 14).Where(t => t != Tile.J).Take(3).Select(Name)),
        "stop" => BotBrain.VoteSecondCharleston(s, 0) ? "no" : "yes",
        "swap" => string.Join(' ', BotBrain.JokerExchanges(s, 0).Select(x => Name(x.natural))),
        "throw" => Name(((BotTurnAct.Discard)BotBrain.OnTurn(s, 0)).Tile),
        "call" => Call(s, Read(q.GetProperty("tile"))).ToString(),
        _ => "",
    });
}

int Call(GameState s, Tile t)
{
    var me = s.Seats[0];
    var have = me.Concealed[t] + me.Concealed.Jokers;
    // Its rules for calling: never flowers, and only with a real tile to match.
    if (t == Tile.F || me.Concealed[t] == 0) return 0;
    s.PendingOptions[0] = new[] { ClaimKind.Pung, ClaimKind.Kong, ClaimKind.Quint }.Where(k => have >= (int)k + 1).ToArray();
    if (BotBrain.DecideClaim(s, 0, t) is not { } claim || claim == ClaimKind.Mahjong) return 0;
    if (literal) return (int)claim + 2;
    var pool = BotBrain.RemainingPool(s, 0);
    var shown = me.Exposures.Select(m => m.Tiles).ToList();
    var (size, least) = (0, 99);
    for (var n = 3; n <= have + 1 && n <= 6; n++)
    {
        var rack = me.Concealed.Clone();
        var naturals = Math.Min(rack[t], n - 1);
        rack.Remove(t, naturals);
        rack.Remove(Tile.J, n - 1 - naturals);
        var group = Enumerable.Repeat(t, naturals + 1).Concat(Enumerable.Repeat(Tile.J, n - 1 - naturals)).ToList();
        var fit = CardMatcher.Analyze(rack, card, pool, [.. shown, group]).FirstOrDefault(f => f.Viable);
        if (fit != null && fit.TilesNeeded < least) (size, least) = (n, fit.TilesNeeded);
    }
    return size;
}

GameState Table(JsonElement q)
{
    var s = new GameState { Card = card, Seed = 0, Dealer = 0, Wall = new Tile[q.GetProperty("wall").GetInt32()] };
    foreach (var t in q.GetProperty("rack").EnumerateArray()) s.Seats[0].Concealed.Add(Read(t));
    foreach (var (melds, seat) in q.GetProperty("melds").EnumerateArray().Zip(s.Seats))
        foreach (var m in melds.EnumerateArray()) seat.Exposures.Add(new(m.EnumerateArray().Select(Read).ToList(), true));
    // It only ever counts everyone's discards together.
    s.Seats[1].Discards.AddRange(q.GetProperty("discards").EnumerateArray().Select(Read));
    return s;
}

static Tile Read(JsonElement t) => t.GetString() switch
{
    "DS" => Tile.DW, "DG" => Tile.DG, "DR" => Tile.DR, var code => TileKinds.FromCode(code!),
};

static string Name(Tile t) => t switch { Tile.DW => "DS", Tile.DG => "DG", Tile.DR => "DR", _ => t.Code() };

// `25 S FF 1111x DDDz` in its notation: `FF XXXX0a DDDc`.
static CardHand Hand(string line, int id)
{
    var f = line.Split(' ', 3);
    var ranks = Regex.Matches(f[2], "[1-9]").Select(m => m.Value[0]).ToList();
    var groups = f[2].Split(' ').SelectMany(w =>
    {
        var suited = "xyz".Contains(w[^1]);
        return Regex.Matches(suited ? w[..^1] : w, @"(.)\1*").Select(m =>
        {
            var suit = suited ? "abc"["xyz".IndexOf(w[^1])].ToString() : "";
            var ch = m.Value[0];
            if (ch == '0') return m.Value;
            if (!char.IsDigit(ch) || !f[1].Contains('S')) return m.Value + suit;
            return new string('X', m.Length) + (ch - ranks.Min()) + suit;
        });
    });
    return new() { Id = id.ToString(), Points = int.Parse(f[0]), Concealed = f[1].Contains('C'), Pattern = string.Join(' ', groups) };
}
