"""fetch_atlas.py <atlas dir> [quest.json or .json.gz ...]: download everything the game data only refers to, in one go.

Reads the whole game data, all quests in it and the given quests, collects every AI, enemy servant, skill, noble
phantasm and common release that is missing, and gets them from the same place as the app (Atlas Academy, JP).
What arrives is read the same way until nothing new is named. Files that exist are kept.
Run it again after an update of the game data or for new quests. Ids nobody has are listed at the end."""
import gzip, json, sys, time, urllib.error, urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

DATA = Path(__file__).resolve().parent.parent / "data"
# folder of the file -> path of the address
PATHS = {"ai_svt": "ai/svt", "ai_field": "ai/field", "svt_nice": "svt", "skill": "skill", "NP": "NP", "common-release": "common-release"}


def read(name):
    return [x for f in sorted(DATA.glob(name)) for x in json.load(open(f))]


def references(doc, buffs_of):
    """Every (folder, id) named in a piece of game data."""
    found, todo = set(), [doc]
    while todo:
        x = todo.pop()
        if isinstance(x, list):
            todo += x
        if not isinstance(x, dict):
            continue
        todo += x.values()
        add = lambda folder, *ids: found.update((folder, i) for i in ids if isinstance(i, int) and i > 0)
        if "enemies" in x and "wave" in x:
            for e in x["enemies"]:
                add("svt_nice", e["svt"]["id"])
                add("ai_svt", e.get("ai", {}).get("aiId"))
            for a in x.get("aiAllocations") or []:
                add("ai_svt", *a["aiIds"])
            add("ai_field", *(a["id"] if isinstance(a, dict) else a for a in x.get("fieldAis") or []))
        if "svals" in x:
            # Buffs that use a skill have its id as their value.
            uses = any(t.endswith(("Function", "FunctionMainOnly")) and not t.startswith("classboard") for t in buffs_of(x))
            for key in ("svals", "svals2", "svals3", "svals4", "svals5"):
                for v in x.get(key) or []:
                    add("common-release", v.get("CommonReleaseId"))
                    add("skill", v.get("SkillID"), v.get("Value") if uses else 0)
                    add("NP", v.get("CounterId") if v.get("UseTreasureDevice") else 0)
        if x.get("cond") == "commonReleaseId":
            add("common-release", *x["vals"][:1])
        if "aiAct" in x:
            add("skill", x["aiAct"].get("skillId"))
        add("skill", *x.get("additionalSkillId") or [], *x.get("overwriteClassPassiveIds") or [])
        for b in x.get("condBranchSkillInfo") or []:
            for b in b if isinstance(b, list) else [b]:
                add("skill", b.get("skillId"))
        for s in x.get("selectTreasureDeviceInfo") or []:
            for s in s if isinstance(s, list) else [s]:
                add("NP", *(t["id"] for t in s.get("treasureDevices") or []))
        add("NP", *x.get("tdTypeChangeIDs") or [])
        add("skill", *(k["id"] for k in (x.get("overwriteEquipSkills") or {}).get("skills") or []))
    return found


def get(out, need):
    folder, id = need
    url = f"https://api.atlasacademy.io/nice/JP/{PATHS[folder]}/{id}"
    for wait in (1, 4, None):
        try:
            with urllib.request.urlopen(urllib.request.Request(url, headers={"User-Agent": "python-client"}), timeout=30) as r:
                data = json.load(r)
            break
        except urllib.error.HTTPError as e:
            if e.code == 404 or wait is None:
                return need, None, str(e)
        except OSError as e:
            if wait is None:
                return need, None, str(e)
        time.sleep(wait)
    f = out / folder / f"{id}.json"
    f.parent.mkdir(parents=True, exist_ok=True)
    f.write_text(json.dumps(data, ensure_ascii=False))
    return need, data, None


def main(out, quests, dry=False):
    base = {f["funcId"]: [b.get("type", "") for b in f.get("buffs") or []] for f in read("baseFunctions.json")}
    buffs_of = lambda f: [b.get("type", "") for b in f.get("buffs") or []] or base.get(f.get("funcId"), [])
    skills, servants = read("baseSkills.json"), read("servants.*.json")
    have = {("skill", s["id"]) for s in skills} | {("svt_nice", s["id"]) for s in servants}
    have |= {("NP", t["id"]) for s in servants for t in s["noblePhantasms"]}
    files = [f for folder in PATHS for f in (out / folder).glob("*.json")]
    have |= {(f.parent.name, int(f.stem)) for f in files}
    docs = [skills, read("baseTds.json"), servants, read("craftEssences.*.json"), read("commandCodes.json"), read("mysticCodes.json"),
            read("questPhases.*.json"), [json.load(gzip.open(q) if str(q).endswith(".gz") else open(q)) for q in quests], [json.load(open(f)) for f in files]]
    failed = []
    while todo := sorted(references(docs, buffs_of) - have):
        print("missing:", {k: sum(n[0] == k for n in todo) for k in PATHS}, flush=True)
        if dry:
            return todo
        have.update(todo)
        with ThreadPoolExecutor(4) as pool:
            got = list(pool.map(lambda n: get(out, n), todo))
        docs = [d for _, d, e in got if e is None]
        failed += [(n, e) for n, _, e in got if e]
    for (folder, id), e in failed:
        print(f"not available: {folder} {id}: {e}")
    return failed


if __name__ == "__main__":
    main(Path(sys.argv[1]), sys.argv[2:])
