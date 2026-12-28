// Runs scenarios in the original Dart simulator and writes the state after every action.
// Run by trace.sh; see README.md.
import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';

import 'package:chaldea/app/battle/interactions/_delegate.dart';
import 'package:chaldea/app/battle/models/battle.dart';
import 'package:chaldea/app/tools/gamedata_loader.dart';
import 'package:chaldea/models/models.dart';

import '../../test_init.dart';

/// No scenario may reach the network: every request fails at once.
class _Offline extends HttpOverrides {
  @override
  HttpClient createHttpClient(SecurityContext? context) => throw const SocketException('offline');
}

List<dynamic> buff(BuffData b) => [
  b.buff.id, b.addOrder, b.count, b.logicTurn, b.param, b.additionalParam, b.intervalTurn, //
  b.ownerUniqueId, b.activatorUniqueId, b.isUsed, b.tdTypeChange?.id, b.checkAct(), b.checkField(), b.vals.Value,
];

List<dynamic>? card(CommandCardData? c) => c == null
    ? null
    : [c.cardType, c.cardIndex, c.cardStrengthen, c.npGain, c.critical, c.td?.id, c.cardDetail.hitsDistribution, c.traits];

Map<String, dynamic>? svt(BattleData b, BattleServantData? s) => s == null
    ? null
    : {
        'uid': s.uniqueId, 'svt': s.svtId, 'limit': s.limitCount, 'lv': s.level, 'hp': s.hp, 'maxHp': s.maxHp, //
        'atk': s.atk, 'np': s.np, 'npLine': s.npLineCount, 'usedNp': s.usedNpThisTurn, 'field': s.fieldIndex,
        'deck': s.deckIndex, 'reduced': s.reducedHp, 'accum': s.accumulationDamage,
        'skills': [for (final k in s.skillInfoList) [k.skill?.id, k.chargeTurn, k.rankUp, k.skillLv]],
        'usable': [for (int i = 0; i < s.skillInfoList.length; i++) s.canUseSkillIgnoreCoolDown(b, i)],
        'passive': s.battleBuff.originalPassiveList.map(buff).toList(),
        'active': s.battleBuff.originalActiveList.map(buff).toList(),
        'code': s.battleBuff.commandCodeList.map(buff).toList(),
        'points': {for (final e in s.curBattlePoints.entries) '${e.key}': [e.value.value, e.value.maxValue]},
        'shift': [s.shiftDeckIndex, s.shiftLowLimit],
        'cards': s.getCards().map(card).toList(), 'npCard': card(s.getNPCard()), 'canNp': s.canNP(),
        'selectNp': s.canSelectNP(b), 'orderChange': s.canOrderChange(),
        'traits': s.getTraits(), 'class': s.logicalClassId, 'attribute': s.attribute.value, 'rarity': s.rarity,
        'lastHitBy': s.lastHitBy?.uniqueId,
      };

Map<String, dynamic> state(BattleData b) => {
  'wave': b.waveCount, 'turn': b.turnCount, 'total': b.totalTurnCount, 'stars': b.criticalStars, //
  'targets': [b.playerTargetIndex, b.enemyTargetIndex], 'win': b.isBattleWin, 'finished': b.isBattleFinished,
  'first': b.isFirstSkillInTurn, 'cardDealt': b.cardDealt,
  'cards': b.currentCards.toList()..sort(), 'cardsLeft': b.remainingCards.toList()..sort(),
  'master': [for (final k in b.masterSkillInfo) [k.skill?.id, k.chargeTurn, k.skillLv]],
  'canMaster': [for (int i = 0; i < b.masterSkillInfo.length; i++) b.canUseMysticCodeSkillIgnoreCoolDown(i)],
  'field': b.fieldBuffs.map(buff).toList(), 'traits': b.getQuestIndividuality(),
  'allies': b.onFieldAllyServants.map((s) => svt(b, s)).toList(),
  'enemies': b.onFieldEnemies.map((s) => svt(b, s)).toList(),
  'backupAllies': b.backupAllyServants.map((s) => svt(b, s)).toList(),
  'backupEnemies': b.backupEnemies.map((s) => svt(b, s)).toList(),
};

void options(BattleData b, Map o) {
  b.options
    ..random = o['random'] ?? b.options.random
    ..threshold = o['threshold'] ?? b.options.threshold
    ..tailoredExecution = o['tailoredExecution'] ?? b.options.tailoredExecution
    ..simulateAi = o['simulateAi'] ?? b.options.simulateAi
    ..simulateEnemy = o['simulateEnemy'] ?? b.options.simulateEnemy;
}

BattleReplayDelegate answers(Map? o) =>
    BattleReplayDelegate(o == null ? null : BattleReplayDelegateData.fromJson(Map<String, dynamic>.from(o)));

Future<void> act(BattleData b, String kind, dynamic v) async {
  switch (kind) {
    case 'skill':
      await b.activateSvtSkill(v[0], v[1]);
    case 'master':
      await b.activateMysticCodeSkill(v);
    case 'custom':
      final BattleServantData? actor = v[2] == null ? null : b.getServantData(v[2]);
      final BaseSkill skill = v[0] is Map ? BaseSkill.fromJson(Map<String, dynamic>.from(v[0])) : db.gameData.baseSkills[v[0]]!;
      await b.activateCustomSkill(actor, skill, v[1], v[3]);
    case 'cards':
      await b.playerTurn([
        for (final c in v as List)
          () {
            final s = b.onFieldAllyServants[c[0]]!;
            final card = c[1] == null ? s.getNPCard()! : s.getCards()[c[1]];
            return CombatAction(s, card..critical = c[2]);
          }(),
      ], allowSkip: true);
    case 'target':
      b.playerTargetIndex = v[0];
      b.enemyTargetIndex = v[1];
    case 'commandSpell':
      await switch (v) {
        'hp' => b.commandSpellRepairHp(),
        'np' => b.commandSpellReleaseNP(),
        _ => b.chargeAllyNP(),
      };
    case 'enemyCard':
      // As EnemyCombatActionSelector makes them.
      final s = b.isPlayerTurn ? null : b.onFieldEnemies.elementAtOrNull(v[0]);
      if (s == null) return;
      if (v[1] == null) {
        await b.playEnemyCard(CombatAction(s, s.getNPCard()!));
        return;
      }
      if (s.niceSvt?.cardDetails[v[1]] == null) return;
      final card = CommandCardData(
        svtId: s.svtId, svtLimit: s.limitCount, uniqueId: s.uniqueId, cardType: v[1], cardDetail: s.niceSvt!.cardDetails[v[1]]!, //
        cardIndex: 1, isTD: false, traits: ConstData.getCardInfo(v[1], 1).individuality.toList(),
      );
      if (CardType.isQAB(v[1])) card.critical = v[2];
      if (CardType.isStrength(v[1])) card.critical = true;
      await b.playEnemyCard(CombatAction(s, card));
    case 'enemySkill':
      final s = b.isPlayerTurn ? null : b.onFieldEnemies.elementAtOrNull(v[0]);
      await s?.activateSkill(b, v[1]);
    case 'enemyEnd':
      if (!b.isPlayerTurn) await b.endEnemyActions();
    case 'skipWave':
      await b.skipWave();
    case 'counter':
      await b.activateCounter(b.onFieldAllyServants[v]!);
    case 'resetCd':
      await b.resetPlayerSkillCD(isMysticCode: v == null, svt: v == null ? null : b.onFieldAllyServants[v]);
    case 'options':
      options(b, v);
    case 'delegate':
      b.delegate = answers(v);
    default:
      throw ArgumentError(kind);
  }
}

Future<List<dynamic>> run(Map<String, dynamic> s) async {
  final out = <dynamic>[];
  final q = s['quest'];
  final json = q is Map ? Map<String, dynamic>.from(q) : db.gameData.questPhases[q[0] * 100 + q[1]]!.toJson();
  final quest = QuestPhase.fromJson(jsonDecode(jsonEncode(json)));
  if ((s['options'] ?? {})['disableEvent'] == true) quest.disableEvent();
  final team = BattleTeamFormation.fromJson(Map<String, dynamic>.from(s['team']));
  final svts = [for (final t in team.svts) await PlayerSvtData.fromStoredData(t)];
  final b = BattleData(delegate: answers(s['delegate']));
  options(b, s['options'] ?? {});
  for (final MapEntry(:key, :value) in ((s['options'] ?? {})['pointBuffs'] ?? {}).entries) {
    b.options.pointBuffs[int.parse(key)] = db.gameData.others.eventPointBuffs[value]!;
  }
  try {
    await b.init(quest, svts, MysticCodeData()..loadStoredData(team.mysticCode));
  } catch (e) {
    return [
      {'error': '$e'},
    ];
  }
  try {
    out.add(state(b));
  } catch (e) {
    return [
      {'error': '$e'},
    ];
  }
  for (final Map a in s['actions']) {
    final MapEntry(:key, :value) = a.entries.single;
    try {
      await act(b, key, value);
      out.add(state(b));
    } catch (e, t) {
      out.add({'error': '$e @ ${t.toString().split('\n').take(3).join(' < ')}'});
      break; // The undo of the app forgets some values, so what follows says nothing.
    }
  }
  return out;
}

/// Quests refer to shared data by id; the app drops that data after loading, so put it back.
void restoreReferences() {
  Map<String, dynamic> read(String name, String id) => {
    for (final f in Directory('${const String.fromEnvironment('APP_PATH')}/game').listSync().whereType<File>())
      if (RegExp('/$name(\\.\\d+)?\\.json\$').hasMatch(f.path))
        for (final Map<String, dynamic> x in jsonDecode(f.readAsStringSync())) '${x[id]}': x,
  };
  GameDataLoader.instance.tmp.gameJson = {
    'baseSkills': read('baseSkills', 'id'), 'baseTds': read('baseTds', 'id'), //
    'baseFunctions': read('baseFunctions', 'funcId'), 'entities': read('entities', 'id'),
  };
}

/// Traces every [of]th line, starting at [part], so that several test files can share the work.
Future<void> trace(int part, int of) async {
  await initiateForTest();
  restoreReferences();
  test('trace', () async {
    HttpOverrides.global = _Offline();
    final input = File(const String.fromEnvironment('SCENARIOS')).readAsLinesSync();
    final sink = File('${const String.fromEnvironment('TRACES')}.$part').openWrite();
    for (int i = part; i < input.length; i += of) {
      sink.writeln(await runZoned(() async => jsonEncode(await run(jsonDecode(input[i]))), zoneSpecification: ZoneSpecification(print: (_, _, _, _) {})));
    }
    await sink.close();
  }, timeout: Timeout.none);
}
