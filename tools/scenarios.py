"""Random scenarios for the parity test:
scenarios.py <game data dir> <kind> <count> <seed> <atlas dir> [quest.json ...] > scenarios.jsonl

kinds: play  whole battles with random parties, skills and cards on the quests of the game data
       func  mostly random functions with values that some skill or noble phantasm uses, so that every
             function and buff type is reached; quests get extra shift, change and call enemies
       ai    like play with simulateAi; quests get random field AIs
       enemy like func with simulateEnemy: after each attack the enemies play cards, noble phantasms and skills
Everything is drawn half at random and half by feature (function type, buff type, value name ..), so
rare effects come up. AIs and common releases missing in the atlas dir are made up and written there.
"""
import collections, copy, glob, json, os, random, sys

d, kind, count, seed, atlas = sys.argv[1], sys.argv[2], int(sys.argv[3]), int(sys.argv[4]), sys.argv[5]
R = random.Random(seed)


def rows(name):
    files = glob.glob(f"{d}/{name}.json") or sorted(glob.glob(f"{d}/{name}.[0-9]*.json"))
    return [x for f in files for x in json.load(open(f))]


FUNCS = {f["funcId"]: f for f in rows("baseFunctions")}
SKILLS = {s["id"]: s for s in rows("baseSkills")}
TDS = {s["id"]: s for s in rows("baseTds")}


def features(x, out, depth=0):
    if isinstance(x, list):
        for y in x:
            features(y, out, depth)
    elif isinstance(x, dict):
        if x.get("funcId") in FUNCS and x is not FUNCS[x["funcId"]]:
            features(FUNCS[x["funcId"]], out, depth + 1)
        for k, v in x.items():
            if k in ("skills", "classPassive", "extraPassive", "appendPassive", "skill") and depth < 3:
                for s in v if isinstance(v, list) else [v]:
                    s = s.get("skill", s) if isinstance(s, dict) else {}
                    features(SKILLS.get(s.get("id"), {}), out, depth + 1)
            if k == "noblePhantasms":
                features([TDS.get(t["id"], {}) for t in v], out, depth + 1)
            out.add(("key", k))
            if k in ("funcType", "funcTargetType"):
                out.add((k, v))
            if k == "buffs":
                out.update(("buff", b.get("type")) for b in v)
            if k in ("svals", "script"):
                for s in v if isinstance(v, list) else [v]:
                    out.update((k, n) for n in s or {})
            if isinstance(v, (dict, list)):
                features(v, out, depth)
    return out


class Pool:
    """Draws items, half of the time by picking a feature first."""

    def __init__(self, items):
        self.items, self.by = items, collections.defaultdict(list)
        for i in items:
            for f in features(i, set()):
                self.by[f].append(i)
        self.names = sorted((f for f, l in self.by.items() if len(l) * 5 < len(items)), key=str)

    def pick(self):
        return R.choice(self.items if not self.names or R.random() < 0.5 else self.by[R.choice(self.names)])


SVTS = Pool([s for s in rows("servants") if s.get("collectionNo", 0) > 0 and s.get("skills")])
CES = Pool([c for c in rows("craftEssences") if c.get("collectionNo", 0) > 0])
CCS = Pool(rows("commandCodes"))
MCS = Pool(rows("mysticCodes"))
PASSIVES = Pool([SKILLS[k["id"]] for s in SVTS.items for k in s.get("extraPassive", []) if k["id"] in SKILLS])
CUSTOM = Pool(list(SKILLS.values()))
BOARDS = {c["classId"]: b for b in rows("classBoards") for c in b["classes"]}
GRAND = {x["baseClassId"]: x["grandClassId"] for g in rows("grandGraphs") for x in g["details"]}
EVENTS = [e for e in rows("events") if e.get("pointBuffs")]
QUESTS = [q for q in rows("questPhases") if any(s.get("enemies") for s in q.get("stages", []))]
QUESTS += [json.load(open(f)) for f in sys.argv[6:]] * 5


def walk(x, found):
    if isinstance(x, list):
        for y in x:
            walk(y, found)
    elif isinstance(x, dict):
        if "svals" in x:
            found.append(x)
        for v in x.values():
            walk(v, found)
    return found


USES = Pool([f for f in walk([list(SKILLS.values()), list(TDS.values()), QUESTS], []) if f.get("funcId") in FUNCS or "funcType" in f])
# Every value seen under each name of the function values and buff scripts, for made-up functions.
VALS, SCRIPTS, ORIGINAL = (collections.defaultdict(list) for _ in range(3))
for f in USES.items:
    for k, v in (f["svals"][0] if f["svals"] else {}).items():
        VALS[k].append(v)
BUFFS = [b for f in [*FUNCS.values(), *USES.items] for b in f.get("buffs", [])]
for b in BUFFS:
    for l, name in ((SCRIPTS, "script"), (ORIGINAL, "originalScript")):
        for k, v in (b.get(name) or {}).items():
            l[k].append(v)
TRAIT = [1, 2, 300, 301, 303, 304, 1000, 2000, 2001, 2002, 2008, 2011, 3004, 3005, 3006, 3021, 4001, 4002, 4003, 5000, 5010]
traits = lambda: R.sample(TRAIT, R.randint(1, 3))
# Names the simulator reads and the data never uses.
MORE = {
    "CondParamAddType": lambda: R.randint(0, 5), "CondParamAddValue": lambda: R.choice([10, 100]), "CondParamAddMaxValue": lambda: R.choice([50, 500]),
    "CondParamAddTargetId": traits, "ParamAddValue": lambda: R.choice([10, 100]), "ParamAddMaxValue": lambda: R.choice([50, 500]),
    "ParamAddSelfIndividuality": traits, "ParamAddOpIndividuality": traits, "ParamAddFieldIndividuality": traits,
    "ParamAddSelfIndividualityAndCheck": lambda: [traits()], "ParamAddFieldIndividualityAndCheck": lambda: [traits()],
    "SnapShotParamAddValue": lambda: R.choice([10, 100]), "SnapShotParamAddMaxValue": lambda: 300, "SnapShotParamAddMaxCount": lambda: 2,
    "SnapShotParamAddSelfIndv": traits, "SnapShotParamAddOpIndv": traits, "SnapShotParamAddFieldIndv": traits,
    "SnapShotParamAddSelfIndividualityAndCheck": lambda: [traits()], "SnapShotParamAddOpIndividualityAndCheck": lambda: [traits()],
    "SnapShotParamAddFieldIndividualityAndCheck": lambda: [traits()],
    "FuncCheckTargetIndividualityTargetType": lambda: R.choice([0, 3, 4, 6]), "FuncCheckTargetIndividualityCountEqual": lambda: R.randint(0, 2),
    "FuncCheckTargetIndividualityCountLower": lambda: R.randint(1, 2), "FuncCheckTargetIndividualityCountHigher": lambda: R.randint(1, 2),
    "TriggeredTargetHpRange": lambda: R.choice(["<500", ">=1000", "1<=/<=900"]), "TriggeredFieldCountTarget": lambda: R.randint(0, 3),
    "TriggeredFieldCountRange": lambda: R.choice(["<3", ">=2", "=3", "1<=/<=2", "!=3"]), "IgnoreValueUp": lambda: 1, "IgnoreDeathRate": lambda: 1,
    "ForceSelfInstantDeath": lambda: 1, "ActMasterGenderType": lambda: R.randint(0, 2), "CheckDead": lambda: 1, "OnFieldCount": lambda: -1,
}
MORE_SCRIPT = {
    "INDIVIDUALITIE_COUNT_ABOVE": lambda: R.randint(1, 2), "INDIVIDUALITIE_COUNT_BELOW": lambda: R.randint(1, 2), "INDIVIDUALITIE": lambda: {"id": R.choice(TRAIT)},
    "individualityCondTargetType": lambda: R.randint(0, 6), "individualityTargetCount": lambda: R.choice(["<2", ">=1", 2, "1/3"]),
    "ckSelfCountIndividuality": traits, "ckOpCountIndividuality": traits, "ckIndvCountAbove": lambda: R.randint(1, 2), "ckIndvCountBelow": lambda: R.randint(1, 3),
    "ProgressSelfTurn": lambda: 1, "ExcludeUnSubStateIndiv": lambda: 1, "IndvAddBuffPassive": lambda: 1, "condGrantorRelativePosition": lambda: R.randint(-1, 1),
    "convert": lambda: {"targetLimit": "all", "convertType": R.choice(["none", "buff", "individuality"]), "targets": [], "targetBuffs": [R.choice(BUFFS)],
                        "targetIndividualities": [{"id": t} for t in R.sample([3004, 3005], 2)], "convertBuffs": [R.choice(BUFFS), R.choice(BUFFS)]},
    "condBuffValue": lambda: [{"buffType": R.choice([3, 11, 13, 42]), "condValue": R.choice([">=100", "<200", "=100"]), "buffIndividualitie": [3004],
                               "buffCheckIndvType": R.randint(0, 3), "valueCondTargetType": R.randint(0, 6)}],
    "CheckOpponentBuffTypes": lambda: ["upAtk", "upCommandall"], "checkIndvType": lambda: R.randint(0, 3),
}
# The types of the app; the data uses only some of them.
FUNC_TYPES = """none addState subState damage damageNp gainStar gainHp gainNp lossNp shortenSkill extendSkill releaseState lossHp instantDeath damageNpPierce
damageNpIndividual addStateShort gainHpPer damageNpStateIndividual hastenNpturn delayNpturn damageNpHpratioHigh damageNpHpratioLow cardReset
replaceMember lossHpSafe damageNpCounter damageNpStateIndividualFix damageNpSafe callServant ptShuffle lossStar changeServant changeBg damageValue
withdraw fixCommandcard shortenBuffturn extendBuffturn shortenBuffcount extendBuffcount changeBgm displayBuffstring resurrection
gainNpBuffIndividualSum setSystemAliveFlag forceInstantDeath damageNpRare gainNpFromTargets gainHpFromTargets lossHpPer lossHpPerSafe
shortenUserEquipSkill quickChangeBg shiftServant damageNpAndOrCheckIndividuality absorbNpturn overwriteDeadType forceAllBuffNoact breakGaugeUp
breakGaugeDown moveToLastSubmember extendUserEquipSkill updateEnemyEntryMaxCountEachTurn expUp qpUp dropUp friendPointUp eventDropUp eventDropRateUp
eventPointUp eventPointRateUp transformServant qpDropUp servantFriendshipUp userEquipExpUp classDropUp enemyEncountCopyRateUp enemyEncountRateUp
enemyProbDown getRewardGift sendSupportFriendPoint movePosition revival damageNpIndividualSum damageValueSafe friendPointUpDuplicate moveState
changeBgmCostume lossCommandSpell gainCommandSpell updateEntryPositions buddyPointUp addFieldChangeToField subFieldBuff eventFortificationPointUp
gainNpIndividualSum setQuestRouteFlag lastUsePlayerSkillCopy changeEnemyMasterFace damageValueSafeOnce addBattleValue setBattleValue gainMultiplyNp
lossMultiplyNp addBattlePoint damageNpBattlePointPhase setNpExecutedState hideOverGauge gainNpTargetSum enemyCountChange displayBattleMessage
generateBattleSkillDrop changeMasterFace enableMasterSkill enableMasterCommandSpell battleModelChange gainNpCriticalstarSum addBattleMissionValue
setBattleMissionValue changeEnemyStatusUiType swapFieldPosition setDisplayDirectBattleMessageInFsm addStateToField addStateShortToField
gainNpFromOtherUsedNpValue hastenNpturnFromOtherUsedNpturn damageFuncType164 damageFuncType165 subBattlePoint setBattleMissionValueAsMax
addStateUserEquipSkillAvailable addStateShortUserEquipSkillAvailable""".split()
BUFF_TYPES = """upCommandatk upStarweight upCriticalpoint downCriticalpoint regainNp regainStar regainHp reduceHp upAtk downAtk upDamage downDamage addDamage
subDamage upNpdamage downNpdamage upDropnp upCriticaldamage downCriticaldamage upSelfdamage downSelfdamage addSelfdamage subSelfdamage avoidance
breakAvoidance invincible upGrantstate downGrantstate upTolerance downTolerance avoidState donotAct donotSkill donotNoble donotRecovery disableGender
guts upHate addIndividuality subIndividuality upDefence downDefence upCommandstar upCommandnp upCommandall downCommandall downStarweight reduceNp
downDropnp upGainHp downGainHp downCommandatk downCommanstar downCommandnpLegacy upCriticalrate downCriticalrate pierceInvincible avoidInstantdeath
upResistInstantdeath upNonresistInstantdeath delayFunction regainNpUsedNoble deadFunction upMaxhp downMaxhp addMaxhp subMaxhp battlestartFunction
wavestartFunction selfturnendFunction damageFunction upGivegainHp downGivegainHp commandattackAfterFunction deadattackFunction upSpecialdefence
downSpecialdefence upDamagedropnp downDamagedropnp entryFunction upChagetd reflectionFunction upGrantSubstate downGrantSubstate upToleranceSubstate
downToleranceSubstate upGrantInstantdeath downGrantInstantdeath gutsRatio upDefencecommandall downDefencecommandall overwriteBattleclass
overwriteClassrelatioAtk overwriteClassrelatioDef upDamageIndividuality downDamageIndividuality upDamageIndividualityActiveonly
downDamageIndividualityActiveonly upNpturnval downNpturnval multiattack upGiveNp downGiveNp upResistanceDelayNpturn downResistanceDelayNpturn
pierceDefence upGutsHp downGutsHp upFuncgainNp downFuncgainNp upFuncHpReduce downFuncHpReduce upDefenceCommanddamage downDefenceCommanddamage
npattackPrevBuff fixCommandcard donotGainnp fieldIndividuality donotActCommandtype upDamageEventPoint upDamageSpecial attackAfterFunction
commandcodeattackBeforeFunction donotNobleCondMismatch donotSelectCommandcard donotReplace shortenUserEquipSkill tdTypeChange overwriteClassRelation
tdTypeChangeArts tdTypeChangeBuster tdTypeChangeQuick commandattackBeforeFunction gutsFunction upCriticalRateDamageTaken downCriticalRateDamageTaken
upCriticalStarDamageTaken downCriticalStarDamageTaken skillRankUp avoidanceIndividuality changeCommandCardType specialInvincible preventDeathByDamage
commandcodeattackAfterFunction attackBeforeFunction donotSkillSelect buffRate invisibleBattleChara counterFunction notTargetSkill hpReduceToRegain
selfturnstartFunction overwriteDeadType upActionCount downActionCount shiftGuts shiftGutsRatio masterSkillValueUp buffConvert subFieldIndividuality
commandcodeattackBeforeFunctionMainOnly commandcodeattackAfterFunctionMainOnly commandattackBeforeFunctionMainOnly commandattackAfterFunctionMainOnly
attackBeforeFunctionMainOnly attackAfterFunctionMainOnly warBoardNotAttacked warBoardIgnoreDefeatpoint skillAfterFunction treasureDeviceAfterFunction
skillAfterFunctionMainOnly treasureDeviceAfterFunctionMainOnly preventInvisibleWhenInstantDeath overwriteSubattribute avoidanceAttackDeathDamage
avoidFunctionExecuteSelf pierceSubdamage continueFunction addSpecialdamage subSpecialdamage addFuncHpReduce subFuncHpReduce changeBgm
confirmCommandFunction skillBeforeFunction skillTargetedBeforeFunction fieldIndividualityChangedFunction treasureDeviceBeforeFunction
stepInAfterFunction shortenSkillAfterUseSkill pierceSpecialInvincible functionedFunction donotActCommandcard upNpdamageIndividualitySum
comboStartFunction comboEndFunction overwriteSvtCardType upDefenceDamage downDefenceDamage upDefenceCriticaldamage downDefenceCriticaldamage
upDefenceNpdamage downDefenceNpdamage upDefenceCommandnp downCommandnp downDefenceCommandnp upDefenceCommandstar downCommandstar
downDefenceCommandstar wavestartAnimationBeforeFunction subFixedSelfdamage overwriteFixedDefenceDamage extendActionCount gutsBeforeFunction
overwriteBuffUseRate upBuffUseRate downBuffUseRate reactiveDamageGainHp upHateToGrantedOpponent upBaseHp addBaseHp substituteInstantDeath
substituteAddState otherTreasureDevicePreBeforeFunction attackPhaseStartFunction treasureDevicePostAfterFunction multiDeadFunction multiGutsFunction
multiGutsBeforeFunction limitMaxNp limitMinNp lastSelfturnprogressFunction addMaxBattlePoint subMaxBattlePoint selfturnprogressFunction
toFieldChangeField toFieldAvoidBuff toFieldSubIndividualityField classboardCommandSpellAfterFunction""".split()
TARGETS = """self ptOne ptAnother ptAll enemy enemyAnother enemyAll ptFull enemyFull ptOther ptOneOther ptRandom enemyOther enemyRandom ptOtherFull enemyOtherFull
ptselectOneSub ptselectSub ptOneAnotherRandom ptSelfAnotherRandom enemyOneAnotherRandom ptSelfAnotherFirst ptSelfBefore ptSelfAfter ptSelfAnotherLast
commandTypeSelfTreasureDevice fieldOther enemyOneNoTargetNoAction ptOneHpLowestValue ptOneHpLowestRate enemyRange handCommandcardRandomOne fieldAll
noTarget fieldRandom playerAttackPreselectTargetPtOne""".split()
TRANSFORM = 600700  # one of two enemies that "transform" decks get
ENEMIES = [e for q in QUESTS for s in q["stages"] for e in s.get("enemies", [])]
NICE = [k for s in SVTS.items for k in s["skills"]]


def some_squares(b):
    ids = [s["id"] for s in b["squares"]] if b else []
    return ids if R.random() < 0.5 else R.sample(ids, len(ids) // 2)


def fighter(e):
    """Make an enemy one whose own data the app has, with skills and a noble phantasm."""
    s = SVTS.pick()
    e["svt"] = {**ENTITIES[s["id"]]}
    nice = [R.choice(s["skills"]) for _ in range(3)]
    e["skills"] = {k: v for i, n in enumerate(nice, 1) for k, v in ((f"skillId{i}", n["id"]), (f"skill{i}", n), (f"skillLv{i}", R.randint(1, 10)))}
    if s.get("noblePhantasms") and R.random() < 0.8:
        td = R.choice(s["noblePhantasms"])
        e["noblePhantasm"] = {"noblePhantasmId": td["id"], "noblePhantasm": td, "noblePhantasmLv": R.randint(1, 5), "noblePhantasmLv1": 1}
        e["chargeTurn"] = R.choice([1, 1, 2, 3])
    e["atk"] = R.choice([e["atk"], 500, 5000])


def enemy_turn():
    out = []
    for _ in range(R.randint(1, 4)):
        s, x = R.randrange(3), R.random()
        out.append({"enemySkill": [s, R.randrange(3)]} if x < 0.3 else {"enemyCard": [s, None if x < 0.5 else R.choice([1, 2, 3]), R.random() < 0.4]})
    return [*out, {"enemyEnd": 0}]


def servant():
    if R.random() < 0.08:
        return None
    s = SVTS.pick()
    limit = R.choice([0, 1, 2, 3, 4, 4, 4] + [int(k) for k in (s.get("profile", {}).get("costume") or {})])
    skills = []
    for n in (1, 2, 3):
        l = [k["id"] for k in s["skills"] if k.get("num") == n]
        skills.append(R.choice(l) if l and R.random() < 0.97 else None)
    tds = [t["id"] for t in s.get("noblePhantasms", [])]
    grand = R.random() < 0.3 and s["classId"] in GRAND
    ce = lambda: {"id": CES.pick()["id"], "limitBreak": R.random() < 0.5, "lv": R.choice([1, 20, 60, 100])}
    o = {
        "svtId": s["id"], "limitCount": limit, "skillIds": skills, "skillLvs": [R.randint(1, 10) for _ in range(3)],
        "appendLvs": [R.randint(0, 10) for _ in range(5)], "tdId": R.choice(tds) if tds and R.random() < 0.98 else 0, "tdLv": R.randint(1, 5),
        "lv": R.choice([1, 60, 80, 90, 100, 120]), "atkFou": R.choice([0, 1000, 2000]), "hpFou": R.choice([0, 1000, 2000]),
        "cardStrengthens": [R.choice([0, 100, 500]) for _ in range(5)],
        "commandCodeIds": [CCS.pick()["id"] if R.random() < 0.3 else None for _ in range(5)],
        "supportType": R.choice(["none", "none", "none", "friend"]), "grandSvt": grand, "transformVal": int(R.random() < 0.3),
    }
    if R.random() < 0.8:
        o["equip1"] = ce()
    if grand:
        o["equip2"], o["equip3"] = ce(), ce()
    if R.random() < 0.6:
        g = BOARDS.get(GRAND.get(s["classId"]))
        o["classBoardData"] = {
            "classBoardSquares": some_squares(BOARDS.get(s["classId"])), "grandClassBoardSquares": some_squares(g) if grand else [],
            "grandBondEquipSkillChange": R.random() < 0.3,
            "classStatistics": [{"classId": c, "type": t, "typeVal": R.randint(0, 200)} for c in (s["classId"], R.choice(list(BOARDS))) for t in range(1, 6)],
        }
    if R.random() < 0.2:
        o["customPassives"], o["customPassiveLvs"] = [{"id": PASSIVES.pick()["id"]}], [1]
    if R.random() < 0.2:
        o["allowedExtraSkills"] = [k["id"] for k in s.get("extraPassive", [])]
    return o


def attack():
    pool = [(s, c) for s in range(3) for c in range(5)]
    if R.random() < 0.35:
        s = R.randrange(3)
        pool = [(s, c) for c in range(5)]
    picks = [[s, c, R.random() < 0.4] for s, c in R.sample(pool, 3)]
    for s in R.sample(range(3), R.choice([0, 1, 1, 2, 3])):
        picks[R.randrange(3)] = [s, None, False]
    return picks[: R.choice([3, 3, 3, 3, 2, 1])]


def answers():
    return {
        "actWeightSelections": [R.randint(0, 2) for _ in range(9)], "skillActSelectSelections": [R.randint(0, 2) for _ in range(9)],
        "tdTypeChanges": [R.randint(1, 3) for _ in range(9)], "ptRandomIndexes": [R.randint(0, 2) for _ in range(20)],
        "canActivateDecisions": [R.random() < 0.6 for _ in range(200)], "damageSelections": [R.randint(900, 1099) for _ in range(60)],
        "replaceMemberIndexes": [[R.randint(0, 2), R.randint(0, 2)] for _ in range(9)],
        "finalChapterRaidClearCount": R.randint(0, 8),
    }


def levels(skill):
    lists = [f.get("svals") for f in skill.get("functions", [])] + [skill["coolDown"]] + [v for v in (skill.get("script") or {}).values() if isinstance(v, list)]
    return min(len(l or [0]) for l in lists) if lists else 1


def invented(npcs):
    """A function that no data has: any type, target, buff type and values."""
    f = copy.deepcopy(R.choice(list(FUNCS.values())))
    if R.random() < 0.6:
        t = R.choice(FUNC_TYPES + ["callServant", "changeServant", "shiftServant", "breakGaugeUp", "breakGaugeDown", "updateEntryPositions", "damageValue", "damageValueSafe", "transformServant"] * 4)
    else:
        t = R.choice(["addState", "addStateShort"])
    v = {"Rate": R.choice([1000, 1000, 1000, 500, -1000]), "Value": R.choice([1, 0, 1, 2, 100, 500, 1000, 3000]), "Turn": R.choice([-1, 1, 3]), "Count": R.choice([-1, 1, 2])}
    for k in R.sample(sorted(VALS), R.choice([0, 1, 2])):
        v[k] = R.choice(VALS[k])
    if R.random() < 0.4:
        fits = R.choice(["", "ParamAdd", "SnapShot", "CondParam", "FuncCheck", "TriggeredField"])
        v.update({k: MORE[k]() for k in MORE if k.startswith(fits) and R.random() < (0.7 if fits else 0.1)})
    if t in ("updateEntryPositions",):
        v["OnPositions"], v["OffPositions"] = [R.randint(1, 4)], [R.randint(1, 4)]
    if "breakGauge" in t:
        v["Value"], v["ChangeMaxBreakGauge"] = R.choice([1, 2]), R.randint(0, 1)
    if t == "transformServant":
        v["Value"], v["Rate"] = R.choice([R.choice(SVTS.items)["id"], TRANSFORM, 100100]), 1000
    if t == "shiftServant":
        v["ShiftNpcId"] = R.choice(npcs or [1])
    if "damageValue" in t or "Hp" in t:
        v["Value"] = R.choice([500, 1000, 20000])
    f.update(funcId=R.randint(1, 999), funcType=t, funcTargetTeam="playerAndEnemy", svals=[v])
    f["funcTargetType"] = R.choice(TARGETS + ["self", "ptAll", "enemy", "enemyAll"] * 6)
    b = copy.deepcopy(R.choice(BUFFS))
    if R.random() < 0.8:
        b["type"] = R.choice(BUFF_TYPES)
    if R.random() < 0.4:
        for l, name in ((SCRIPTS, "script"), (ORIGINAL, "originalScript")):
            b[name] = {k: R.choice(l[k]) for k in R.sample(sorted(l), R.choice([0, 1, 2]))}
    if R.random() < 0.3:
        x = {k: MORE_SCRIPT[k]() for k in R.sample(sorted(MORE_SCRIPT), R.choice([1, 2, 3]))}
        parsed = ("convert", "CheckOpponentBuffTypes", "checkIndvType")
        b["script"], b["originalScript"] = {k: x[k] for k in x if k in parsed}, {k: x[k] for k in x if k not in parsed}
    b.update({k: [{"id": t} for t in traits()] for k in ("ckSelfIndv", "ckOpIndv") if R.random() < 0.15})
    if R.random() < 0.05:
        b["type"], v["CounterId"], v["CounterLv"] = "counterFunction", R.choice([1, 2, 3, *[R.choice(list(TDS))] * 2]), 1
        v[R.choice(["UseAttack", "UseTreasureDevice"])] = 1
    v.setdefault("SkillID", R.choice(CUSTOM.items)["id"])
    v.setdefault("SkillLV", 1)
    f["buffs"] = [b]
    return f


CONST = json.load(open(f"{d}/constData.json"))
ACTIONS = {a: [*x.get("plusTypes", []), *x.get("minusTypes", [])] for a, x in CONST["buffActions"].items()}
ACTIONS = {a: l for a, l in ACTIONS.items() if l}
FOCUS = [a for a in ACTIONS if any(w in a.lower() for w in ("invincible", "avoid", "guts", "substitute", "prevent", "pierce", "death", "counter", "delay", "reflect", "relation"))]


def wrap(f, lv=1):
    return {**CUSTOM.items[0], "id": 1, "coolDown": [1], "functions": [f], "script": {}}


def buff_on(action, target, npcs):
    """A lasting buff that takes part in one of the simulator's buff actions."""
    f = invented(npcs)
    f.update(funcType="addState", funcTargetType=target, functvals=[], funcquestTvals=[])
    b, v = f["buffs"][0], {"Rate": 5000, "Turn": R.choice([-1, 3]), "Count": R.choice([-1, 1]), "Value": R.choice([1, 100, 1000, 3000]), "ForceAddState": 1}
    b.update(type=R.choice(ACTIONS[action]), ckSelfIndv=[], ckOpIndv=[])
    v["SkillID"], v["SkillLV"] = R.choice(CUSTOM.items)["id"], 1
    if "ubstitute" in action:
        v[R.choice(["SubstituteSkillId", "ResistSkillId"])] = R.choice(CUSTOM.items)["id"]
        v[R.choice(["SubstituteRate", "SubstituteResist"])] = R.choice([-1000, 0, 1000])
    b["script"], b["originalScript"] = {}, {}
    if "ierce" in action and R.random() < 0.7:
        b["originalScript"]["NotPierceIndividuality"] = [[R.choice([3004, 3018, 3022])]]
    f["svals"] = [v]
    return f


def duel(npcs, team):
    """Buffs on both sides and then something that meets them."""
    out, ally = [], R.randrange(3)
    pick = lambda: R.choice(FOCUS) if R.random() < 0.6 else R.choice(sorted(ACTIONS))
    for _ in range(R.randint(1, 2)):
        out.append({"custom": [wrap(buff_on(pick(), "self", npcs)), 1, ally + 1, True]})
        out.append({"custom": [wrap(buff_on(pick(), "enemyAll", npcs)), 1, ally + 1, True]})
    x = R.random()
    if x < 0.35:
        f = buff_on(R.choice(sorted(ACTIONS)), "self", npcs)
        v = f["svals"][0]
        s = team[ally] or {}
        td = R.random() < 0.6
        v["CounterId"], v["CounterLv"], v["CounterOc"] = (s.get("tdId") or 1) if td else R.randint(1, 3), R.randint(1, 5), R.randint(1, 5)
        v["UseTreasureDevice" if td else "UseAttack"] = 1
        v["Turn"], v["Count"] = 3, -1
        out += [{"custom": [wrap(f), 1, ally + 1, True]}, {"counter": ally}]
    elif x < 0.6:
        f = invented(npcs)
        f.update(funcType=R.choice(["instantDeath", "forceInstantDeath", "subState", "lossHp", "lossHpPer", "damageValue"]), funcTargetType="enemyAll", functvals=[], funcquestTvals=[])
        f["traitVals"] = [{"id": t} for t in (3004, 3005)]
        f["svals"] = [{"Rate": 1000, "Value": R.choice([1000, 100000]), "Value2": 0}]
        out.append({"custom": [wrap(f), 1, ally + 1, True]})
    out += [{"commandSpell": "charge"}, {"cards": [[ally, None, False], [ally, 0, False], [ally, 1, True]]}]
    return out


def made_up(npcs):
    """A skill of functions that other skills use, aimed at what this quest has."""
    fs = []
    for _ in range(R.choice([1, 1, 2, 3])):
        f = copy.deepcopy(USES.pick())
        if R.random() < 0.4:
            f = invented(npcs)
        for l in ("svals", "svals2", "svals3", "svals4", "svals5"):
            for v in f.get(l) or []:
                for k in ("ShiftNpcId",) if npcs else ():
                    if k in v:
                        v[k] = R.choice(npcs)
                if R.random() < 0.9:
                    for k in ("EventId", "ActSet", "ActSelectIndex"):
                        v.pop(k, None)
        fs.append(f)
    base = CUSTOM.pick()
    return {**base, "id": R.randint(1, 999), "functions": fs, **({} if R.random() < 0.3 else {"script": {}})}


def custom(npcs=()):
    actor = R.choice([1, 2, 3, 7, 7, 8, 9] * 3 + list(range(1, 14)) + [None])
    skill = made_up(npcs) if R.random() < 0.6 else CUSTOM.pick()
    types = [FUNCS.get(f.get("funcId"), f).get("funcType") or f["funcType"] for f in skill["functions"]]
    if any(t.startswith("damage") and "Value" not in t for t in types):
        return custom(npcs)  # needs a card
    lv = R.randint(1, max(1, levels(skill)))
    return {"custom": [skill if skill["id"] < 1000 else skill["id"], lv, actor, R.random() < 0.6]}


def action(npcs):
    x = R.random()
    if kind in ("func", "enemy") and x < (0.6 if kind == "func" else 0.3):
        return custom(npcs)
    if kind in ("func", "enemy"):
        x = R.random()
    if x < 0.30:
        return {"skill": [R.randrange(3), R.randrange(3)]}
    if x < 0.40:
        return {"master": R.randrange(3)}
    if x < 0.48:
        return {"commandSpell": R.choice(["hp", "np", "charge", "charge", "charge"])}
    if x < 0.51:
        return {"target": [R.randrange(3), R.choice([0, 0, 0, 0, 1, 2])]}
    if x < 0.56:
        return {"options": {"threshold": R.choice([1, 500, 800, 1000, 1000]), "random": R.choice([900, 1000, 1099])}}
    if x < 0.58:
        return {"resetCd": R.choice([None, 0, 1, 2])}
    if x < 0.59:
        return {"skipWave": 0}
    if x < 0.65:
        return {"counter": R.randrange(3)}
    if x < 0.67:
        return {"cards": []}
    if x < 0.72:
        return custom(npcs)
    return {"cards": attack()}


def write(name, value):
    if not os.path.exists(f"{atlas}/{name}.json"):
        os.makedirs(os.path.dirname(f"{atlas}/{name}"), exist_ok=True)
        json.dump(value, open(f"{atlas}/{name}.json", "w"))


def ai_file(field, i):
    """A made-up NiceAiCollection, with conditions the simulator reads."""
    ais = []
    for n in range(R.choice([1, 1, 2, 3])):
        cond = R.choice(["none"] * 6 + ["turn", "commonReleaseId", "checkSelfIndividuality", "checkSelfBuffIndividuality", "existIndividualityOpponentFront", "existIndividualityOpponentCenter", "existIndividualityOpponentBack", "hpLower"])
        vals = {"none": [], "turn": [R.randint(1, 2)], "commonReleaseId": [R.choice([40153903, 40159003])]}.get(cond, [R.choice([1, 2, 300, 301, 1000, 2000, -1, -2000, 3004])])
        skill = R.choice(NICE)
        act = "anytime" if field else R.choice(["reactionWavestart", "afterTurnPlayerEnd", "reactionTurnstart", "reactionPlayeractionstart"])
        ais.append({
            "id": i, "idx": n + 1, "actNumInt": 0, "actNum": act, "priority": R.choice([1, 100]), "probability": 100,
            "cond": cond, "condNegative": R.random() < 0.2, "vals": vals, "timing": R.choice([1, 2, 5, 6]) if field else None,
            "aiAct": {"id": n, "type": "skillId" if n == 0 else R.choice(["skillId", "attack", "none"]), "target": R.choice(["random"] * 5 + ["none"]),
                      "targetIndividuality": [{"id": 2000}] if R.random() < 0.1 else [], "skillId": skill["id"], "skillLv": 1, "skill": skill},
            "avals": [0, 0], "parentAis": {}, "infoText": "",
        })
    write(f"{'field' if field else 'svt'}/{i}", {"mainAis": ais, "relatedAis": [], "relatedQuests": []})


def quest():
    """A quest, changed at random, and the npc ids added to it."""
    q = copy.deepcopy(R.choice(QUESTS))
    if kind == "play":
        return (q if "aiId" in q else [q["id"], q["phase"]]) if q["id"] * 100 + q["phase"] in BUNDLED else q, [], {}
    npcs, points = [], {}
    raid = R.random() < 0.15
    if raid:
        q["id"] = R.choice([4000801, 4000808, 4000809, 4000848])
    elif R.random() < 0.15:
        q["warId"] = 8405
    elif R.random() < 0.3:
        e = R.choice(EVENTS)
        wars = [w for w in WARS if w.get("eventId") == e["id"]]
        if wars:
            q["warId"] = wars[0]["id"]
        points = {str(i): b["id"] for i, b in enumerate(R.sample(e["pointBuffs"], min(3, len(e["pointBuffs"]))))}
    if R.random() < 0.3 and EVENT_PASSIVES and not raid:
        p, w = R.choice(EVENT_PASSIVES)
        q["warId"], q["openedAt"] = w, p["startedAt"] + R.choice([-10, 1, 86400])
        q["closedAt"] = min(q["openedAt"] + R.choice([86400, 86400 * 20]), 2**31)
    x = q["extraDetail"] = dict(q.get("extraDetail") or {})
    if R.random() < 0.4:
        x["isUseGrandBoard"] = 1
    if R.random() < 0.1:
        ks = [CUSTOM.pick() for _ in range(3)]
        x[R.choice(["overwriteEquipSkills", "addEquipSkills"])] = {"iconId": 0, "skills": [{"id": k["id"], "lv": 1} for k in ks]}
        for k in ks:
            write(f"skill/{k['id']}", {**k, "num": 1})  # the app always asks the server for these
    if R.random() < 0.2:
        q["flags"] = [*q.get("flags", []), "enemyImmediateAppear"]
    for s in q["stages"]:
        es = s.get("enemies", [])
        main = [e for e in es if e.get("deck", "enemy") == "enemy"]
        if R.random() < 0.6 and main:
            decks = {}
            for deck, n in (("shift", 3), ("change", 1), ("call", 2), ("transform", 1)):
                for i in range(n):
                    e = copy.deepcopy(R.choice(ENEMIES))
                    if deck == "transform":
                        e["svt"] = {**ENTITIES[R.choice([TRANSFORM, TRANSFORM, 100100])]}
                    e.update(deck=deck, deckId=i + 1, npcId=900 + len(npcs), uniqueId=900 + len(npcs))
                    npcs.append(e["npcId"])
                    decks.setdefault(deck, []).append(e["npcId"])
                    es.append(e)
            for e in main:
                x = e["enemyScript"] = dict(e.get("enemyScript") or {})
                if R.random() < 0.7:
                    x["shift"] = decks["shift"][: R.randint(1, 3)]
                    x.pop("shiftPosition", None)
                    if R.random() < 0.2:
                        x["shiftPosition"] = R.choice([-1, 0, 1, 2])
                    if R.random() < 0.2:
                        x["dispBreakShift"] = 1
                if R.random() < 0.4:
                    x["change"] = decks["change"] + decks["shift"][:1]
                if R.random() < 0.3:
                    x["call"] = decks["call"]
                e["hp"] = R.choice([e["hp"], 5000, 60000])
            s["call"] = decks["call"]
        if R.random() < 0.2:
            order = list(range(1, 7))
            R.shuffle(order)
            s["originalScript"] = {**(s.get("originalScript") or {}), R.choice(["enemyAutoTargetOrder", "enemyEntryOrder"]): "/,".join(map(str, order[: R.choice([3, 6])]))}
        if kind == "ai" and R.random() < 0.6:
            s["fieldAis"] = s.get("fieldAis") or [{"id": R.randint(1, 60), "day": 0}]
        else:
            s["fieldAis"] = s.get("fieldAis") if kind == "ai" else []
        for a in s["fieldAis"] or []:
            ai_file(True, a["id"])
        for e in es if kind == "enemy" else ():
            if R.random() < 0.8:
                fighter(e)
        for e in es:
            if raid and R.random() < 0.3:
                e["ai"]["aiId"] = 404350
            elif q["warId"] == 8405 and R.random() < 0.5:
                e["ai"]["aiId"] = 94150530
            elif kind == "ai" and R.random() < 0.5:
                e["ai"]["aiId"] = R.randint(1, 120)
            if (e.get("ai") or {}).get("aiId"):
                ai_file(False, e["ai"]["aiId"])
    return q, npcs, points


ENTITIES = {e["id"]: e for e in rows("entities")}
BUNDLED = {q["id"] * 100 + q["phase"] for q in rows("questPhases")}
WARS = rows("wars")
WAR_OF = {w["eventId"]: w["id"] for w in WARS if w.get("eventId")}
EVENT_PASSIVES = [(p, WAR_OF[p["eventId"]]) for s in SVTS.items for k in s.get("extraPassive", []) for p in k.get("extraPassive", []) if p.get("eventId") in WAR_OF]
for i in (40153903, 40159003):
    write(f"common-release/{i}", [{"id": i, "priority": 0, "condGroup": R.randint(0, 1), "condType": t, "condId": c, "condNum": 0}
                                  for t, c in R.sample([("selfIndividuality", 1), ("selfIndividuality", -2000), ("questClear", 1), ("svtGet", 1)], 2)])
ai_file(False, 404480)
for i in [94152227, 94152228, *range(94152201, 94152208)]:  # the raids' own skills, not in the game data
    write(f"skill/{i}", {**CUSTOM.pick(), "id": i, "num": 1})

for _ in range(count):
    q, npcs, points = quest()
    svts = [servant() for _ in range(6)]
    actions = [action(npcs) for _ in range(25)]
    if kind in ("func", "enemy") and R.random() < (0.5 if kind == "func" else 0.3):
        actions = [a for _ in range(5) for a in duel(npcs, svts)]
    if kind == "enemy":
        actions = [x for a in actions for x in ([a, *enemy_turn()] if "cards" in a else [{"target": [R.randrange(3), R.randrange(3)]}] if "skipWave" in a else [a])]
    print(json.dumps({
        "quest": q, "actions": actions[:60], "delegate": answers(),
        "options": {"tailoredExecution": R.random() < 0.2, "threshold": R.choice([1000, 1000, 500]), "disableEvent": R.random() < 0.05,
                    "simulateAi": kind == "ai", **({"simulateEnemy": True} if kind == "enemy" else {}), "pointBuffs": points},
        "team": {**({"svts": svts} if R.random() < 0.9 else {"onFieldSvts": svts[:3], "backupSvts": svts[3:]}),
                 "mysticCode": {"mysticCodeId": MCS.pick()["id"], "level": R.randint(1, 10)}},
    }))
