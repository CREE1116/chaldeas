"""python tests/test_python.py: the helpers around the engine: servants by id, the observation by name, errors."""
import json, sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import numpy as np

import chaldeas as ce

ce.load()
altria = ce.servant(100100, tdLv=1)
assert altria["skillIds"] == [2695650, 756450, 501650] and altria["tdId"] == 100102 and altria["lv"] == 90 and altria["tdLv"] == 1
for bad in (lambda: ce.servant(1), lambda: ce.Battle((94061640, 1), [1])):
    try:
        bad()
    except ValueError as e:
        assert "servant 1 is not" in str(e)
    else:
        raise AssertionError("must be refused")

# Every playable servant can be made from its id alone, with skills and a noble phantasm.
ids = [x["id"] for f in Path(ce.__file__).parent.glob("data/servants.*.json") for x in json.loads(f.read_text()) if x["collectionNo"] and x.get("type") != "enemyCollectionDetail"]
bare = [i for i in ids if not all(ce.servant(i)["skillIds"]) or not ce.servant(i)["tdId"] or not ce.Battle((94061640, 1), [i], scripted=True).state()["allies"][0]]
assert len(ids) > 400 and not bare, bare

b = ce.Battle((94061640, 1), [altria, 501900, 504500, None, 100100], mystic_code=(20, 10), seed=1)
batch = ce.Batch(b, 64, seed=0)
rng, seen = np.random.default_rng(0), 0
for _ in range(40):
    v = ce.view(batch.obs)
    assert v.shape == (64,) and np.shares_memory(v, batch.obs)
    for i in range(0, 64, 9):
        s, o = batch.battles[i].state(), v[i]
        for side, key in ((o["allies"], "allies"), (o["enemies"], "enemies")):
            for u, x in zip(side, s[key]):
                assert bool(u["exists"]) == bool(x)
                if x:
                    names = {"svt": "svt", "uid": "uid", "level": "lv", "hp": "hp", "max_hp": "maxHp", "atk": "atk", "np": "np", "class": "class", "attribute": "attribute", "limit": "limit"}
                    assert all(u[k] == x[n] for k, n in names.items()), (u, x)
                    assert u["buff_count"] == len(x["active"])
                    seen += 1
        assert o["spells"] == s["commandSpells"] and [[c["servant"], c["card"], c["type"], c["crit"]] for c in o["hand"]][: len(s["hand"])] == [h[:4] for h in s["hand"]]
    batch.step((rng.random(batch.mask.shape) * batch.mask).argmax(1))
    batch.reset(np.flatnonzero(batch.results))
story = ce.story_quests()
assert not story or ce.Battle(story[1000607, 4], [100100]).state()["enemies"]
print("ok:", seen, "units compared,", len(story), "story quests")
