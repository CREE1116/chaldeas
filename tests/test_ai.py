"""python tests/test_ai.py: each kind of enemy AI in a hand-made battle. Most rows end the battle when they fire."""
import json, sys, tempfile, warnings
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import chaldeas as ce

root = Path(__file__).resolve().parent.parent
ce.load(root / "data", root / "data/atlas")
warnings.simplefilter("error")  # nothing here may be reported as missing
folder = Path(tempfile.mkdtemp())
used = 990000
ALTRIA = {"svtId": 100100, "limitCount": 4, "lv": 90, "skillIds": [2695650, 756450, 501650], "tdId": 100102}
TEMPLATE = json.loads((root / "data/questPhases.1.json").read_text())[0]["stages"][0]["enemies"][0]
SKILLS = {}
for f in ("ai_svt/307810", "ai_field/301700"):
    d = json.loads((root / f"data/atlas/{f}.json").read_text())
    rows = d["mainAis"] + [r for l in d["relatedAis"] for r in (l if isinstance(l, list) else [l])]
    SKILLS.update({r["aiAct"]["skillId"]: r["aiAct"]["skill"] for r in rows if r["aiAct"].get("skill")})
COPY, REVIVE = 94081500, 962115


def ai(*rows, field=False):
    """rows: (moment, condition, vals, act, more); for a field the moment is the timing."""
    global used
    used += 1
    main = []
    for i, (now, cond, vals, act, *more) in enumerate(rows):
        more = more[0] if more else {}
        a = {"id": i + 1, "type": act, "target": more.get("target", "random"), "targetIndividuality": [], "script": {}}
        if "skill" in more:
            a |= {"skillId": more["skill"]["id"], "skillLv": 1, "skill": more["skill"]}
        r = {"id": used, "idx": i + 1, "actNumInt": -1 if field else now, "actNum": "anytime", "priority": more.get("priority", len(rows) - i), "probability": 100}
        r |= {"cond": cond, "condNegative": more.get("not", False), "vals": vals, "aiAct": a, "avals": [more.get("next", 0), 0], "infoText": ""}
        main.append(r | ({"timing": now} if field else {}))
    group = main[-1]["id"]
    d = folder / ("ai_field" if field else "ai_svt")
    d.mkdir(exist_ok=True)
    (d / f"{group}.json").write_text(json.dumps({"mainAis": main, "relatedAis": []}))
    ce.load_atlas(folder)
    return group


ATTACK = (-1, "none", [], "attack")


def battle(*rows, field=(), enemies=({},), stage={}, quest={}, **more):
    id = ai(*rows, ATTACK)
    l = [{**TEMPLATE, "deckId": i + 1, "npcId": i + 1, "hp": 10**8, "atk": 10, "ai": {"aiId": id, "actPriority": 1, "maxActNum": 3}, **e} for i, e in enumerate(enemies)]
    stage = {"wave": 1, "enemies": l, "fieldAis": [{"id": ai(*field, field=True)}] if field else [], **stage}
    return ce.Battle({"id": 1, "phase": 1, "individuality": [], "stages": [stage], **quest}, [ALTRIA] * 6, (20, 10), seed=3, **more)


def over(b):
    s = b.state()
    return s["finished"] and ("won" if s["win"] else "lost")


def ends(b, *actions):
    """After which action does the battle end, and how?"""
    for i, a in enumerate(actions):
        b.play(a)
        if over(b):
            return i + 1, over(b)
    return None


name = {ce.describe(i): i for i in range(457)}
skill = lambda s, k: next(i for d, i in name.items() if d[0] == "skill" and d[1:3] == (s, k))
master = lambda k: next(i for d, i in name.items() if d[0] == "master" and d[1] == k)
TURN = ce.cards(0, 1, 2)
END = "battleEnd"
turns = [TURN] * 8

# What the players did this turn.
assert ends(battle((-3, "countPlayerSkillEqual", [2], END)), skill(0, 1), skill(1, 1)) == (2, "won")
assert ends(battle((-3, "countPlayerSkillEqual", [2], END)), skill(0, 1), TURN, skill(1, 1)) is None
assert ends(battle((-3, "countPlayerSkillEqual", [1], END)), master(0)) is None
assert ends(battle((-3, "countPlayerSkillEqualIncludeMasterSkill", [1], END)), master(0)) == (1, "won")
assert ends(battle((-3, "checkUseMasterSkillIndexThisTurn", [2], END)), master(0), master(1)) == (2, "won")
assert ends(battle((-13, "countAvailablePlayerAndMasterSkillEqual", [11], END)), skill(0, 1), TURN) == (2, "won")

# Turns and acts.
assert ends(battle((-4, "fieldturnMultiple", [3], END)), *turns) == (3, "won")
assert ends(battle((-5, "charactorTurnHigher", [2], END)), *turns) == (2, "won")
assert ends(battle((4, "none", [], END)), *turns) == (2, "won")  # the fourth act, three acts a turn
assert ends(battle((-1, "actcountMultiple", [5], "loseEnd")), *turns) == (2, "lost")
assert ends(battle((-1, "checkPtLowerTdturn", [1], END), enemies=[{"chargeTurn": 3}]), *turns) == (3, "won")

# The field, in every place of a turn; Pt are the enemies.
for timing, when in ((2, 2), (3, 2), (4, 2), (5, 2), (6, 2)):
    b = battle(field=[(timing, "turnHigher", [2], "loseEnd")])
    assert ends(b, *turns) == ((when, "lost") if timing > 3 else (1, "lost")), timing
assert ends(battle(field=[(6, "countAlivePtAll", [1], END)]), TURN) == (1, "won")
assert ends(battle(field=[(6, "countAliveOpponentAll", [1], END)]), *turns) is None

# Breaking a bar and dying.
weak = {"hp": 1, "enemyScript": {"shift": [77]}}
bars = [weak, {"deck": "shift", "npcId": 77, "deckId": 1}]
play = lambda b: (b.play(TURN), over(b))[1]
assert play(battle((-17, "none", [], END), enemies=bars)) == "won"
assert play(battle((-19, "none", [], "loseEnd"), enemies=bars)) == "lost"
assert play(battle((-16, "none", [], "loseEnd"), enemies=[{"hp": 1}])) == "lost"
assert play(battle((-6, "none", [], "loseEnd"), enemies=[{"hp": 1}])) == "lost"
assert play(battle(field=[(-6, "countAlivePtAll", [1], "loseEnd")], enemies=[{"hp": 1}, {}])) == "lost"
b = battle(field=[(-6, "none", [], "skillId", {"skill": SKILLS[REVIVE]})], enemies=[{"hp": 1}])
assert not play(b) and b.state()["enemies"][0]["hp"] == 1 and b.state()["wave"] == 1

# The boss dies: the others leave with it.
assert play(battle(enemies=[{"hp": 1, "enemyScript": {"leader": True}}, {}, {}])) == "won"
assert not play(battle(enemies=[{"hp": 1}, {}, {}]))

# The observation says how it ends: key unit, bars to break, HP to reach;
# for the battle the last turn, the turn to survive and the enemies that may be left.
def told(b):
    v = ce.view(ce.Batch(b, 1, fresh=False).obs)[0]
    unit = lambda u: [int(u[k]) for k in ("key", "breaks_to_end", "hp_to_end")]
    return unit(v["allies"][0]), unit(v["enemies"][0]), [int(v[k]) for k in ("turn_limit", "survive_turn", "enemies_to_end", "ends_otherwise")]


no = [0, 0, 0]
assert told(battle()) == (no, no, [0, 0, 0, 0])
assert told(battle(enemies=[{"enemyScript": {"leader": True}}])) == (no, [1, 0, 0], [0, 0, 0, 0])
last = {"deck": "shift", "deckId": 1, "ai": {"aiId": ai((-10, "none", [], END)), "actPriority": 1, "maxActNum": 3}}
bars3 = [{"hp": 1, "enemyScript": {"shift": [77, 78]}}, {"deck": "shift", "npcId": 77, "deckId": 1, "hp": 1}, {**last, "npcId": 78}]
b = battle(enemies=bars3)
assert told(b) == (no, [0, 2, 0], [0, 0, 0, 0])
assert not play(b) and told(b)[1] == [0, 1, 0] and play(b) == "won"
assert told(battle((-1, "hpLower", [400], END)))[1] == [0, 0, 400]
assert told(battle(stage={"turn": 5, "limitAct": "lose"}))[2] == [5, 0, 0, 0]
for timing, n in ((6, 3), (5, 3), (2, 2)):
    b = battle(field=[(timing, "turnHigher", [3], END)])
    assert told(b)[2] == [0, n, 0, 0] and ends(b, *turns) == (n, "won"), timing
assert told(battle(field=[(6, "none", [], END)]))[2] == [0, 1, 0, 0]
assert told(battle(field=[(-6, "countPtRestLower", [2], END)], enemies=[{}, {}, {}]))[2] == [0, 0, 2, 0]
must = battle(field=[(6, "checkOpponentAllIndividuality", [100100], "loseEnd", {"not": True})])
assert told(must)[0] == [1, 0, 0]
assert told(battle((-6, "none", [], END)))[1:] == ([1, 0, 0], [0, 0, 0, 0])
gone = [(-6, "checkPtIndividuality", [9001], END, {"not": True})]
assert told(battle(field=gone, enemies=[{"traits": [{"id": 9001}]}, {}]))[1:] == ([1, 0, 0], [0, 0, 0, 0])
assert told(battle(field=[(6, "checkPtIndividuality", [6001], END)]))[2] == [0, 0, 0, 1]

# Rules of the quest: a last turn, no command spells, no master skills.
assert ends(battle(stage={"turn": 3, "limitAct": "lose"}), *turns) == (3, "lost")
assert ends(battle(stage={"turn": 3, "limitAct": "win"}), *turns) == (3, "won")
assert play(battle(stage={"turn": 1, "limitAct": "lose"}, enemies=[{"hp": 1}])) == "won"
kinds = lambda **k: {ce.describe(i)[0] for i in ce.Batch(battle(quest=k), 1).mask[0].nonzero()[0]}
assert {"master", "spell"} <= kinds()
assert kinds(flags=["disableCommandSpeel"]) == kinds() - {"spell"}
assert kinds(flags=["disableMasterSkill"]) == kinds() - {"master"}

# A servant of the player's own with an AI: its Pt are the players, and only the kinds named have it.
for kind, end in (("own", (1, "won")), ("npc", None)):
    more = {"aiIds": [ai((-7, "countAlivePtAll", [6], END))], "individuality": {"id": 100100}, "applySvtType": [kind]}
    assert ends(battle(stage={"aiAllocations": [more]}), TURN) == end, kind

# A copied skill, and the player's own choice of target survives what the enemies aim at.
b = battle((-3, "countPlayerSkillHigher", [1], "skillId", {"skill": SKILLS[COPY]}), enemies=[{}, {}])
b.play(next(i for d, i in name.items() if d == ("target", 1)))
b.play(skill(0, 1))
s = b.state()
assert [len(e["active"]) for e in s["enemies"] if e] == [1, 1], [e and e["active"] for e in s["enemies"]]
assert s["targets"][1] == 1, s["targets"]
b.play(master(0))
assert [len(e["active"]) for e in b.state()["enemies"] if e] == [1, 1]
print("ok")
