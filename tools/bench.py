"""Speed: python tools/bench.py <game data dir> [threads]"""
import os, sys, time
from pathlib import Path
import numpy as np
sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import chaldeas as ce

ce.load(sys.argv[1])
threads = int(sys.argv[2]) if len(sys.argv) > 2 else os.cpu_count()


def svt(id, skills, td, **more):
    return {"svtId": id, "limitCount": 4, "lv": 90, "skillIds": skills, "skillLvs": [10] * 3, "tdId": td, "tdLv": 5, "atkFou": 1000, "hpFou": 1000,
            "equip1": {"id": 9400340, "limitBreak": True, "lv": 100}, **more}


import json, glob
rows = [s for f in sorted(glob.glob(sys.argv[1] + "/servants*.json")) for s in json.load(open(f))]
by = {s["id"]: s for s in rows}
def full(id):
    s = by[id]
    return svt(id, [[k["id"] for k in s["skills"] if k.get("num") == n][-1] for n in (1, 2, 3)], s["noblePhantasms"][-1]["id"])


team = [full(i) for i in (100100, 501900, 504500, 100100, 501900, 504500)]
quest = next(q for f in glob.glob(sys.argv[1] + "/questPhases*.json") for q in json.load(open(f)) if len(q["stages"]) == 3 and all(len(s["enemies"]) == 3 for s in q["stages"]))
start = ce.Battle((quest["id"], quest["phase"]), team)
n = 512
batch = ce.Batch(start, n, seed=0, threads=threads)
turns = steps = games = 0
obs, mask, res = batch.obs, batch.mask, batch.results
rng = np.random.default_rng(0)
t = time.time()
while time.time() - t < 5:
    ids = (rng.random(mask.shape, np.float32) * mask).argmax(1)  # any legal action
    obs, mask, res = batch.step(ids)
    steps += n
    turns += int((ids < 336).sum())
    done = np.flatnonzero(res > 0)
    games += len(done)
    if len(done):
        batch.reset(done)
t = time.time() - t
print(f"{threads} threads: {steps / t:,.0f} steps/s, {turns / t:,.0f} turns/s, {games / t:,.0f} finished battles/s")
