"""python tools/fetch_data.py [folder]: download Chaldea's game data (about 80 files); files already there with the right size stay.
Then run tools/fetch_atlas.py for the enemy AIs and the rest that Chaldea reads online."""
import json, os, sys, urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

URL = os.environ.get("CHALDEA_DATA_URL", "https://data.chaldea.center/")
out = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).resolve().parent.parent / "data"


def read(name):
    request = urllib.request.Request(URL + name, headers={"User-Agent": "python-client"})
    with urllib.request.urlopen(request, timeout=120) as r:
        return r.read()


def fetch(f):
    to = out / f["filename"]
    if to.exists() and to.stat().st_size == f["size"]:
        return 0
    body = read(f["filename"])
    if len(body) != f["size"]:
        raise SystemExit(f"{f['filename']}: {len(body)} bytes instead of {f['size']}, run this again")
    to.write_bytes(body)
    return 1


out.mkdir(parents=True, exist_ok=True)
version = read("version.json")
with ThreadPoolExecutor(4) as pool:
    new = sum(pool.map(fetch, json.loads(version)["files"].values()))
(out / "version.json").write_bytes(version)
print(f"{new} files downloaded to {out}")
