"""Chaldeas: FGO battles for training, a Rust port of Chaldea's battle simulator. See README.md.

    import chaldeas as ce
    ce.load()
    batch = ce.Batch(ce.Battle(ce.story_quests()[1000607, 4], [100100, 501900, 504500]), 512)
    obs, mask, results = batch.step(actions)
    ce.view(obs)["enemies"]["hp"]
"""
import ctypes, functools, glob, gzip, json, os, sys, warnings
from pathlib import Path

_ROOT = Path(__file__).resolve().parent
_NAME = {"darwin": "libchaldeas.dylib", "win32": "chaldeas.dll"}.get(sys.platform, "libchaldeas.so")
_P, _S = ctypes.c_void_p, ctypes.c_char_p
_FILE = os.environ.get("CHALDEAS_LIB") or str(_ROOT / "target/release" / _NAME)
if not os.path.exists(_FILE):
    raise ImportError(f"{_FILE} is not built yet: run `cargo build --release` in {_ROOT}")
_lib = ctypes.CDLL(_FILE)
for _f, _ret, _args in [
    ("load", _P, [_S]), ("load_atlas", _P, [_S]), ("new", _P, [_S, ctypes.POINTER(_P)]), ("clone", _P, [_P]), ("copy", None, [_P, _P]),
    ("free", None, [_P]), ("free_str", None, [_P]), ("act", _P, [_P, _S]), ("state", _P, [_P]), ("sizes", None, [_P]),
    ("step", None, [_P, ctypes.c_size_t, _P, _P, _P, _P, _P, ctypes.c_size_t]), ("play", _P, [_P, ctypes.c_size_t]), ("missing", _P, [_P]),
    ("restart", _P, [_P, ctypes.c_uint64]), ("seed", None, [_P, ctypes.c_uint64]), ("code", ctypes.c_int32, [ctypes.c_int32, _S]),
    ("servant", _P, [ctypes.c_int64, ctypes.c_int64]),
]:
    _x = getattr(_lib, "ce_" + _f)
    _x.restype, _x.argtypes = _ret, _args

_sizes = (ctypes.c_int32 * 9)()
_lib.ce_sizes(_sizes)
ACTIONS, OBS, GLOBALS, HAND, DECK, UNITS, UNIT, BUFFS, BUFF = _sizes
_SKILL, _MASTER, _SPELL, _TARGET, _END = 336, 417, 444, 450, 456


# What the observation holds, in order: (name, how many). SPEC.md says what each means.
_GLOBAL_FIELDS = [
    ("finished", 1), ("won", 1), ("wave", 1), ("waves", 1), ("turn", 1), ("total_turn", 1), ("stars", 1), ("ally_target", 1),
    ("enemy_target", 1), ("ally_bench", 1), ("enemy_bench", 1), ("first_skill", 1), ("master_cooldown", 3), ("master_ready", 3),
    ("spells", 1), ("cards_left", 1), ("master_skill", 3), ("master_level", 3), ("turn_limit", 1), ("survive_turn", 1),
    ("enemies_to_end", 1), ("ends_otherwise", 1),
]
_HAND_FIELDS = [("servant", 1), ("card", 1), ("type", 1), ("crit", 1), ("playable", 1)]
_BUFF_FIELDS = [("id", 1), ("type", 1), ("value", 1), ("turns", 1), ("count", 1)]
_UNIT_FIELDS = [
    ("exists", 1), ("svt", 1), ("uid", 1), ("level", 1), ("hp", 1), ("max_hp", 1), ("atk", 1), ("np", 1), ("charge", 1),
    ("max_charge", 1), ("class", 1), ("attribute", 1), ("rarity", 1), ("np_ready", 1), ("can_swap", 1), ("can_act", 1),
    ("np_card", 1), ("np_all", 1), ("limit", 1), ("breaks", 1), ("skill_cooldown", 3), ("skill_ready", 3), ("cards", 5), ("guts", 1),
    ("invincible", 1), ("evade", 1), ("buff_count", 1), ("skill", 3), ("np_id", 1), ("crit_rate", 1), ("skill_level", 3),
    ("np_level", 1), ("key", 1), ("breaks_to_end", 1), ("hp_to_end", 1),
]


@functools.cache
def _dtype():
    import numpy as np

    def fields(l):
        return [(k, np.int32, n) if n > 1 else (k, np.int32) for k, n in l]

    unit = np.dtype(fields(_UNIT_FIELDS) + [("buffs", fields(_BUFF_FIELDS), BUFFS)])
    t = np.dtype(fields(_GLOBAL_FIELDS) + [("hand", fields(_HAND_FIELDS), 5), ("deck", np.int32, DECK), ("allies", unit, 3), ("enemies", unit, 6), ("bench", unit, 3)])
    assert t.itemsize == OBS * 4 and unit.itemsize == (UNIT + BUFFS * BUFF) * 4, "the library and __init__.py differ: build again"
    return t


def view(obs):
    """The same numbers by name, without a copy: view(batch.obs)["enemies"]["hp"] has the shape (battles, 6)."""
    return obs.view(_dtype())[..., 0]


def _text(p):
    try:
        return ctypes.string_at(p).decode()
    finally:
        _lib.ce_free_str(p)


def _check(p):
    if p:
        raise ValueError(_text(p))


def code(kind, name):
    """The number of a "func", "target" or "buff" type name; buff types have it in the observation."""
    return _lib.ce_code(("func", "target", "buff").index(kind), name.encode())


def describe(id):
    """An action number in words: ("cards", slot, slot, slot) with slots 0-4 the dealt cards and 5-7 the noble phantasms,
    ("skill", servant, skill, target, choice), ("master", skill, target, choice), ("spell", 0 HP / 1 NP, target),
    ("target", enemy) or ("end",)."""
    if id < _SKILL:
        free = list(range(8))
        return ("cards", free.pop(id // 42), free.pop(id // 6 % 7), free.pop(id % 6))
    if id < _MASTER:
        x = id - _SKILL
        return ("skill", x // 27, x // 9 % 3, x // 3 % 3, x % 3)
    if id < _SPELL:
        x = id - _MASTER
        return ("master", x // 9, x // 3 % 3, x % 3)
    if id < _TARGET:
        return ("spell", (id - _SPELL) // 3, (id - _SPELL) % 3)
    return ("target", id - _TARGET) if id < _END else ("end",)


def cards(a, b, c):
    """The action number of three slots in this order."""
    b2, c2 = b - (b > a), c - (c > a) - (c > b)
    return a * 42 + b2 * 6 + c2


def load(game_dir=_ROOT / "data", atlas_dir=None):
    """Read Chaldea's game data, and Atlas Academy JSON (ai_svt/, ai_field/, svt_nice/, common-release/, skill/, NP/)
    from atlas_dir or the folder atlas in game_dir. Once per process, before anything else."""
    _check(_lib.ce_load(str(game_dir).encode()))
    atlas_dir = atlas_dir or Path(game_dir) / "atlas"
    if os.path.isdir(atlas_dir):
        load_atlas(atlas_dir)


def _object(p):
    x = json.loads(_text(p))
    if "error" in x:
        raise ValueError(x["error"])
    return x


def servant(id, limit=4, **more):
    """A servant for a team: highest level without grails, newest skills at 10 and noble phantasm at 5, no craft essence.
    more replaces or adds keys of the saved-team format: lv=120, tdLv=1, equip1={"id": 9400340, "limitBreak": True, "lv": 100}."""
    return {**_object(_lib.ce_servant(id, limit)), **more}


def story_quests(folder=_ROOT.parent / "data/story_quests"):
    """{(quest id, phase): quest for Battle} of Laplace's story files, only those with enemies."""
    return {
        (q["id"], int(p)): x
        for f in sorted(glob.glob(str(Path(folder) / "war_*.json.gz")))
        for q in json.loads(gzip.open(f).read())["quests"]
        for p, x in q["phases"].items()
        if any(s.get("enemies") for s in x.get("stages", []))
    }


def load_atlas(atlas_dir):
    """Add Atlas Academy JSON after load."""
    _check(_lib.ce_load_atlas(str(atlas_dir).encode()))


class Battle:
    """One battle. A refused action raises ValueError and leaves the battle as it was.

    quest: (id, phase) of a quest in the game data, or the quest JSON of Atlas Academy
    team: up to 6 servants (the first 3 start on the field): a servant's id, what servant() gives, or None for an empty place
    mystic_code: (id, level)
    seed: the same seed and the same actions give the same battle; None draws one
    options: isGirl, pointBuffs, disableEvent
    scripted: no dice, hand or enemy decisions, like the app; then the options simulateAi, simulateEnemy,
              random (900-1099), threshold and tailoredExecution apply too. For checking damage and for comparing
              with the original.
    """

    def __init__(self, quest, team, mystic_code=(210, 10), delegate=None, seed=None, scripted=False, **options):
        team = {"svts": [servant(s) if isinstance(s, int) else s for s in team], "mysticCode": {"mysticCodeId": mystic_code[0], "level": mystic_code[1]}}
        scenario = {"quest": quest, "team": team, "options": options, "delegate": delegate or {}, "scripted": scripted}
        if seed is not None:
            scenario["seed"] = seed
        err = _P()
        self._p = _lib.ce_new(json.dumps(scenario).encode(), ctypes.byref(err))
        if not self._p:
            _check(err.value)
        missing = [] if scripted else self.missing()
        if missing:
            warnings.warn(f"enemies will not act quite like in the game, not available: {', '.join(missing)}", stacklevel=2)

    def __del__(self):
        if getattr(self, "_p", None):
            _lib.ce_free(self._p)
            self._p = None

    def clone(self):
        new = object.__new__(Battle)
        new._p = _lib.ce_clone(self._p)
        return new

    def copy_from(self, other):
        """Become a copy of other; the cheap way to start over."""
        _lib.ce_copy(self._p, other._p)

    def restart(self, seed):
        """Go back to the start of the battle, with this luck."""
        _check(_lib.ce_restart(self._p, seed))

    def reseed(self, seed):
        """Change what chance brings from now on; what has been dealt stays."""
        _lib.ce_seed(self._p, seed)

    def missing(self):
        """What the quest's enemies need and is not loaded or not supported."""
        return json.loads(_text(_lib.ce_missing(self._p)))

    def play(self, id):
        """Do an action by its number, see describe."""
        _check(_lib.ce_play(self._p, id))

    def act(self, **action):
        """One action of the scenario format, e.g. act(skill=[0, 2]) or act(master=1)."""
        _check(_lib.ce_act(self._p, json.dumps(action).encode()))

    def state(self):
        """Everything about the battle as plain data; slow, for looking and debugging."""
        return _object(_lib.ce_state(self._p))

    def answer(self, **answers):
        """Prepare answers for the next questions, by the names of Chaldea's replay data:
        replaceMemberIndexes=[[0, 1]], skillActSelectSelections=[0], tdTypeChanges=[1], canActivateDecisions=[True] .."""
        self.act(delegate=answers)

    def target(self, ally, enemy):
        self.act(target=[ally, enemy])

    def use_skill(self, slot, skill):
        self.act(skill=[slot, skill])

    def use_master_skill(self, skill):
        self.act(master=skill)

    def order_change(self, front, back, skill=2):
        """Swap on-field place front with bench place back using a mystic code skill."""
        self.answer(replaceMemberIndexes=[[front, back]])
        self.use_master_skill(skill)

    def execute_cards(self, cards):
        """Play the turn. A card is (slot, card 0-4 or None for the noble phantasm); it must be in state()["hand"].
        [] skips the turn. A third value, critical, counts only in scripted battles."""
        self.act(cards=[[c[0], c[1], len(c) > 2 and bool(c[2])] for c in cards])


class Batch:
    """Many battles of one start, stepped together with numpy arrays.

    obs and mask always show the battles as they are now; mask[i, id] says whether battle i allows the action.
    """

    def __init__(self, template, n, seed=None, fresh=True, threads=os.cpu_count() or 1):
        """fresh: every battle starts from the beginning with its own luck. Otherwise they go on from where
        template is, which is what a search needs."""
        import numpy as np

        self.np, self.template, self.fresh, self.threads = np, template, fresh, threads
        self._rng, self._seeds = np.random.default_rng(seed), np.zeros(n, np.uint64)
        self.battles = [template.clone() for _ in range(n)]
        self._ptrs = (_P * n)(*[b._p for b in self.battles])
        self.obs = np.zeros((n, OBS), np.int32)
        self.mask = np.zeros((n, ACTIONS), np.uint8)
        self.results = np.zeros(n, np.int32)
        self.reset()

    def step(self, actions):
        """One action number for each battle, -1 for nothing, -2 as reset does. Returns (obs, mask, results); results: 0 going on,
        1 won, 2 lost. The arrays are reused. A refused action raises; the other battles have moved on."""
        a = self.np.ascontiguousarray(actions, self.np.int32)
        if a.shape != (len(self.battles),):
            raise ValueError(f"actions must have the shape {(len(self.battles),)}")
        _lib.ce_step(self._ptrs, len(a), a.ctypes.data, self._seeds.ctypes.data, self.results.ctypes.data, self.obs.ctypes.data, self.mask.ctypes.data, self.threads)
        for i in self.np.flatnonzero(self.results < 0)[:1]:
            self.battles[i].clone().play(int(a[i]))  # raises with the reason
            raise ValueError(f"battle {i} refused action {a[i]}")
        return self.obs, self.mask, self.results

    def reset(self, which=None):
        """Start the battles with these indices (default all) over, with new luck."""
        which = self.np.arange(len(self.battles)) if which is None else self.np.asarray(which, self.np.intp)
        self._seeds[which] = self._rng.integers(2**63, size=len(which), dtype=self.np.uint64)
        a = self.np.full(len(self.battles), -1)
        if self.fresh:
            a[which] = -2
        else:
            for i in which:
                self.battles[i].copy_from(self.template)
                self.battles[i].reseed(int(self._seeds[i]))
        self.step(a)


from .skill_book import SkillBook  # noqa: E402
