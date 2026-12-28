"""What every skill and noble phantasm does, by the ids that the observation gives.

    book = SkillBook("data", "data/atlas")
    book.add(quest)                          # skills that only this quest object has
    book.text("skill", 756450, 10)           # one line for people
    book.of("skill")[756450]["effects"]      # everything as data
    table = book.table("skill")              # numbers for a model
    table.effects[book.rows("skill", obs_ids), level - 1, 0]

python skill_book.py <game data dir> <atlas dir> <out.json> writes the whole book as JSON.
"""
import json, sys
from collections import namedtuple
from pathlib import Path

LEVELS, OVERCHARGE, EFFECTS = {"skill": 10, "np": 5}, {"skill": 1, "np": 5}, 12
# Of an effect in the table. team: 0 both sides, 1 only allies, 2 only enemies. trait: first one its target needs;
# own: first one the bearer of the buff or its card needs (this tells Buster, Arts and Quick apart); against: first one the opponent needs. Numbers are the game's: NP 100 = 1%, chances and most buffs 10 = 1%.
FIELDS = ("func", "target", "team", "buff", "value", "turns", "count", "rate", "trait", "own", "against")
TEAMS = ("playerAndEnemy", "player", "enemy")
Table = namedtuple("Table", "ids effects cooldown")


def _ids(traits):
    return [t["id"] if isinstance(t, dict) else t for t in traits or []]


class SkillBook:
    def __init__(self, data, atlas=None):
        data = Path(data)
        self._functions = {f["funcId"]: f for f in json.load(open(data / "baseFunctions.json"))}
        self._books, self._tables = {"skill": {}, "np": {}}, {}
        self.add([json.load(open(data / f)) for f in ("baseSkills.json", "baseTds.json")])
        for folder in ("skill", "NP", "svt_nice", "ai_svt", "ai_field") if atlas else ():
            for f in sorted((Path(atlas) / folder).glob("*.json")):
                self.add(json.load(open(f)))

    def of(self, kind):
        """{id: what it is} for "skill" or "np"."""
        return self._books[kind]

    def add(self, doc):
        """Take over every skill and noble phantasm somewhere inside this game data. Known ids stay as they are."""
        todo = [doc]
        while todo:
            x = todo.pop()
            if isinstance(x, list):
                todo += x
            elif isinstance(x, dict):
                todo += x.values()
                if isinstance(x.get("functions"), list) and "id" in x:
                    kind = "np" if "npGain" in x else "skill" if "coolDown" in x else None
                    if kind and x["id"] not in self._books[kind]:
                        self._books[kind][x["id"]] = self._entry(x)
                        self._tables.pop(kind, None)

    def _entry(self, x):
        effects = []
        for f in x["functions"]:
            f = {**self._functions.get(f.get("funcId"), {}), **f}
            first = (f.get("svals") or [{}])[0]
            # One list per overcharge, each with one set of values per level; only what differs from the first is given.
            by_overcharge = [[{**first, **v} for v in f[k]] for k in ("svals", "svals2", "svals3", "svals4", "svals5") if f.get(k)]
            buff = (f.get("buffs") or [{}])[0]
            get = lambda name, default: [[v.get(name, default) for v in l] for l in by_overcharge]
            effects.append({
                "func": f.get("funcType", "none"), "target": f.get("funcTargetType", "self"), "team": f.get("funcTargetTeam", TEAMS[0]),
                "buff": buff.get("type", ""), "buffId": buff.get("id", 0), "name": buff.get("name") or f.get("funcPopupText") or "",
                "value": get("Value", 0), "turns": get("Turn", 0), "count": get("Count", 0), "rate": get("Rate", 1000),
                "traits": _ids(f.get("functvals")), "own": _ids(buff.get("ckSelfIndv")), "against": _ids(buff.get("ckOpIndv")),
                "field": _ids(f.get("funcquestTvals")),
                "values": by_overcharge,  # all of them, for what has no place of its own
            })
        return {"name": x.get("name", ""), "type": x.get("type", ""), "cooldown": x.get("coolDown") or [0], "effects": effects}

    def text(self, kind, id, level=1, overcharge=1):
        """In one line, with the game's names of effects."""
        x = self.of(kind)[id]
        parts = []
        for e in x["effects"]:
            at = lambda name: _at(e[name], overcharge - 1, level - 1)
            more = [f"{at('turns')} turns" * (at("turns") > 0), f"{at('count')} times" * (at("count") > 0), f"chance {at('rate') / 10:g}%" * (0 < at("rate") < 1000),
                    f"needs {e['traits']}" * bool(e["traits"]), f"for {e['own']}" * bool(e["own"]), f"against {e['against']}" * bool(e["against"]), f"{e['team']} only" * (e["team"] != TEAMS[0])]
            parts.append(" ".join([e["buff"] or e["func"], str(at("value")), "to", e["target"], *(f"({m})" for m in more if m)]))
        cooldown = f", cooldown {_at([x['cooldown']], 0, level - 1)}" if kind == "skill" else ""
        return f"{x['name']} (lv {level}{cooldown}): " + "; ".join(parts)

    def table(self, kind):
        """ids; effects as int32 [row, level, overcharge, 12 effects, FIELDS]; cooldown [row, level]. Row 0 is nothing.

        Every level has its values, also where the game gives only one. Of more than 12 effects (0.1% of the skills)
        the first ones are in."""
        import numpy as np
        import chaldeas as ce

        if kind not in self._tables:
            ids = sorted(self.of(kind))
            effects = np.zeros((len(ids) + 1, LEVELS[kind], OVERCHARGE[kind], EFFECTS, len(FIELDS)), np.int32)
            cooldown = np.zeros((len(ids) + 1, LEVELS[kind]), np.int32)
            codes = {}
            code = lambda *k: codes.setdefault(k, None) or codes.update({k: ce.code(*k)}) or codes[k]
            for row, id in enumerate(ids, 1):
                x = self.of(kind)[id]
                cooldown[row] = [_at([x["cooldown"]], 0, lv) for lv in range(LEVELS[kind])]
                for i, e in enumerate(x["effects"][:EFFECTS]):
                    fixed = code("func", e["func"]), code("target", e["target"]), TEAMS.index(e["team"]), code("buff", e["buff"]) if e["buff"] else 0
                    need = (e["traits"] or [0])[0], (e["own"] or [0])[0], (e["against"] or [0])[0]
                    for oc in range(OVERCHARGE[kind]):
                        for lv in range(LEVELS[kind]):
                            effects[row, lv, oc, i] = np.clip((*fixed, *(_at(e[k], oc, lv) for k in ("value", "turns", "count", "rate")), *need), -(2**31), 2**31 - 1)
            self._tables[kind] = Table(np.array([0, *ids]), effects, cooldown)
        return self._tables[kind]

    def rows(self, kind, ids):
        """The rows of these ids in the table; 0 for id 0. An unknown id raises, since it would look like no skill."""
        import numpy as np

        known, ids = self.table(kind).ids, np.asarray(ids)
        r = np.searchsorted(known, ids).clip(max=len(known) - 1)
        if (bad := known[r] != ids).any():
            raise KeyError(f"{kind} {np.unique(ids[bad])[:5].tolist()} not in the book: add the quest or run tools/fetch_atlas.py")
        return r


def _at(lists, overcharge, level):
    l = lists[min(overcharge, len(lists) - 1)] if lists else [0]
    v = l[min(level, len(l) - 1)] if l else 0
    return v if isinstance(v, int) else 0


if __name__ == "__main__":
    book = SkillBook(*sys.argv[1:3])
    out = {k: {i: book.of(k)[i] for i in sorted(book.of(k))} for k in ("skill", "np")}
    Path(sys.argv[3]).write_text(json.dumps(out, ensure_ascii=False))
    print({k: len(v) for k, v in out.items()})
