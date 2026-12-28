"""python tests/test_engine.py: random games by the numbered actions, checking the rules along the way."""
import collections, json, multiprocessing, os, sys, warnings
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import chaldeas as ce
from chaldeas import SkillBook

root = Path(__file__).resolve().parent.parent
ce.load(root / "data", root / "data/atlas")
warnings.simplefilter("ignore")
fixture = [json.loads(l)["scenario"] for l in open(root / "tests/parity.jsonl")]


def play(number):
    """Random games of one team; returns what happened in them."""
    s, rng = fixture[number], np.random.default_rng(number)
    seen, games, refused, named = collections.Counter(), collections.Counter(), collections.Counter(), collections.Counter()
    mc = s["team"]["mysticCode"]
    options = {k: v for k, v in s["options"].items() if k in ("pointBuffs", "disableEvent")}
    try:
        start = ce.Battle(s["quest"], s["team"]["svts"], (mc["mysticCodeId"], mc["level"]), seed=1, **options)
    except ValueError as e:
        refused[str(e)] += 1
        return seen, games, refused, named
    n = 6
    batch = ce.Batch(start, n, seed=2, threads=3)
    one = [b.clone() for b in batch.battles]
    for _ in range(60):
        ids = np.array([rng.choice(np.flatnonzero(m)) if m.any() else -1 for m in batch.mask])
        # An illegal number is refused and changes nothing.
        i = int(rng.integers(n))
        bad = int(rng.choice(np.flatnonzero(batch.mask[i] == 0)))
        before = one[i].state()
        try:
            one[i].play(bad)
            raise SystemExit(f"{ce.describe(bad)} was not refused")
        except ValueError:
            assert one[i].state() == before
        for i, b in enumerate(one):
            if ids[i] >= 0:
                old = b.state()
                try:
                    b.play(int(ids[i]))
                except ValueError as e:
                    refused[str(e)] += 1
                    ids[i] = -1
                    continue
                kind, new = ce.describe(int(ids[i])), b.state()
                seen[kind[0]] += 1
                if kind[0] in ("cards", "end") and not new["finished"]:
                    hp = lambda s: sum(u["hp"] for u in s["allies"] + s["backupAllies"] if u)
                    seen["turns that cost HP"] += hp(new) < hp(old)
                    seen["turns"] += 1
        # The batch and the single battles go the same way.
        obs, mask, res = batch.step(ids)
        for i, b in enumerate(one):
            st = b.state()
            assert batch.battles[i].state() == st, ce.describe(int(ids[i]))
            assert res[i] == (1 if st["win"] else 2 if st["finished"] else 0)
            assert (obs[i, 6], obs[i, 18]) == (round(st["stars"] * 1000), st["commandSpells"])
            hand = [h for h in st["hand"] if h]
            assert len({(h[0], h[1]) for h in hand}) == len(hand) <= 5
            assert all(h[3] <= 100 for h in hand) and sum(h[3] for h in hand) <= min(int(st["stars"]), 50) * 10
            for k, h in enumerate(st["hand"]):
                assert list(obs[i, ce.GLOBALS + k * ce.HAND :][:4]) == (h or [0] * 4)
            units = obs[i, ce.GLOBALS + 5 * ce.HAND + ce.DECK :].reshape(ce.UNITS, -1)
            for o, u in zip(units, (st["allies"] + [None] * 3)[:3] + (st["enemies"] + [None] * 6)[:6] + (st["backupAllies"] + [None] * 3)[:3]):
                assert o[0] == (u is not None)
                if u:
                    assert (o[4], o[5], o[7], o[34]) == (u["hp"], u["maxHp"], u["np"], len(u["active"])), (o[:40], u)
                    skills = [[k[0], k[3]] if k[0] else [0, 0] for k in u["skills"][:3]]
                    assert o[[35, 40, 36, 41, 37, 42]].reshape(3, 2)[: len(skills)].tolist() == skills, (o[35:44], skills)
                    assert o[45] <= o[19], (o[45], o[19])
                    named.update(("skill", int(k)) for k in o[35:38] if k)
                    named.update(("np", int(k)) for k in o[38:39] if k)
            assert mask[i].any() != st["finished"], st["finished"]
        for i in np.flatnonzero(res):
            games[int(res[i])] += 1
            seed = int(rng.integers(2**63))
            one[i].restart(seed)
            batch.battles[i].restart(seed)
        batch.step(np.full(n, -1))
    return seen, games, refused, named


with multiprocessing.get_context("fork").Pool(min(6, os.cpu_count())) as pool:
    parts = pool.map(play, [i for i, s in enumerate(fixture) if "svts" in s["team"]], 1)
seen, games, refused, named = (sum(l, collections.Counter()) for l in zip(*parts))

start = ce.Battle(fixture[0]["quest"], fixture[0]["team"]["svts"])


# The same seed gives the same battle, another seed another one.
def run(seed):
    b = ce.Batch(start, 1, seed=seed)
    for _ in range(30):
        b.step([int(np.flatnonzero(b.mask[0])[0]) if b.mask[0].any() else -1])
    return b.battles[0].state()


assert run(5) == run(5) != run(6)

for id in range(336):
    assert ce.cards(*ce.describe(id)[1:]) == id

# Three turns of three servants deal all 15 cards once, damage varies and the enemy hits everyone.
altria = {"svtId": 100100, "limitCount": 4, "lv": 90, "skillIds": [2695650, 756450, 501650], "tdId": 100102}
quest = json.load(open(root / "data/questPhases.1.json"))[0]
quest["stages"] = quest["stages"][:1]
quest["stages"][0]["enemies"] = [{**quest["stages"][0]["enemies"][0], "hp": 10**8, "atk": 1000, "deckId": 1, "ai": {"aiId": 0, "actPriority": 1, "maxActNum": 3}}]
damage, hits = set(), collections.Counter()
for seed in range(20):
    b = ce.Battle(quest, [altria] * 3, seed=seed)
    for _ in range(3):
        hands = []
        for _ in range(3):
            old = b.state()
            hands += [(h[0], h[1]) for h in old["hand"]]
            b.play(ce.cards(0, 1, 2))
            new = b.state()
            damage.add(old["enemies"][0]["hp"] - new["enemies"][0]["hp"])
            hits.update(i for i, (x, y) in enumerate(zip(old["allies"], new["allies"])) if x and y and y["hp"] < x["hp"])
        assert len(set(hands)) == 15, hands
assert len(damage) > 100 and len(hits) == 3, (len(damage), hits)
# The skill book knows what the observation names, and says the same as the game's own numbers.
book = SkillBook(root / "data", root / "data/atlas")
for s in fixture:
    book.add(s["quest"])
unknown = [k for k in named if k[1] not in book.of(k[0])]
assert not unknown, unknown[:10]
assert book.text("skill", 756450, 10).startswith("竜の炉心 B (lv 10, cooldown 5): upCommandall 500 to self (1 turns)")
table = book.table("skill")
row = book.rows("skill", np.array([0, 756450]))
assert row[0] == 0 and table.effects[0].max() == 0
assert list(table.effects[row[1], 9, 0, 0, 3:6]) == [ce.code("buff", "upCommandall"), 500, 1] and table.cooldown[row[1], 9] == 5
print("ok:", dict(seen), "| won/lost:", dict(games))
for e, k in refused.most_common():
    print(f"  refused {k}: {e[:150]}")
