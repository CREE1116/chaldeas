# 칼데아스 (chaldeas)

[Chaldea](https://github.com/chaldea-center/chaldea) 앱의 전투 시뮬레이터(Laplace)를 Rust로 옮긴 AI 학습용 엔진입니다. 기준은 커밋 `c520393d981e58762786d802c998c43e5ee61b2e`(v2.6.3+993)이고, 함수 단위로 원본과 나란히 둔 이식입니다.

규격과 검증 범위는 [SPEC.md](SPEC.md)에 있습니다. Fate/Grand Order의 비공식 팬 프로젝트이며, 게임이나 Chaldea 개발진과 관련이 없습니다.

## 라이선스

[AGPL-3.0](LICENSE). 원본 [Chaldea](https://github.com/chaldea-center/chaldea)(저작권은 Chaldea 기여자들에게 있음, AGPL-3.0)의 Dart 코드를 2026년 12월에 Rust로 옮기고, 손패·주사위·스타 분배·적 AI·배치 실행·파이썬 인터페이스를 더한 수정본입니다. 이 엔진을 포함해 배포하거나 네트워크 서비스로 제공하면 소스를 공개해야 합니다.

게임 데이터는 이 저장소에 없습니다. 게임의 데이터와 이름, 문구의 권리는 각 권리자에게 있습니다. `tests/parity.jsonl`에는 원본과 대조하는 데 필요한 데이터 조각이 들어 있습니다.

## 준비

Rust, Python 3.9 이상, numpy가 필요합니다. 폴더 이름이 곧 패키지 이름이므로 `chaldeas`로 받습니다.

```bash
git clone https://github.com/CREE1116/chaldeas && cd chaldeas
cargo build --release
python tools/fetch_data.py
python tools/fetch_atlas.py data/atlas
```

`fetch_data.py`는 Chaldea의 게임 데이터를, `fetch_atlas.py`는 거기 없는 적 AI·스킬·보구를 [Atlas Academy](https://atlasacademy.io)에서 `data/`(깃 제외)로 받습니다. 새 데이터로는 `tests/parity.jsonl`의 정답이 달라질 수 있고, 그러면 새로 뽑아야 합니다.

## 사용

이 폴더가 그대로 파이썬 패키지입니다. `chaldeas/`가 들어 있는 폴더에서 실행하면 바로 `import chaldeas`가 되고, 다른 곳에서는 그 폴더를 `PYTHONPATH`에 넣습니다.

```python
import chaldeas as ce

ce.load()                               # data/ 와 data/atlas/. 다른 곳이면 ce.load("게임 데이터", "atlas")
quest = (94061640, 1)                   # 게임 데이터에 든 (퀘스트 id, phase), 또는 Atlas Academy의 퀘스트 JSON
altria = ce.servant(100100, equip1={"id": 9400340, "limitBreak": True, "lv": 100})
b = ce.Battle(quest, [altria, 501900, 504500, 100100], mystic_code=(20, 10), seed=1)
b.state()["hand"]                       # 다섯 장: [서번트 자리, 카드, 종류, 크리티컬 %]
b.use_skill(0, 0)                       # 서번트 0의 스킬 1
b.order_change(0, 0)                    # 마스터 스킬 3번으로 전열 0 ↔ 후열 0
b.play(ce.cards(0, 3, 4))               # 손패 0번, 3번, 4번. 이어서 적 턴까지 진행 (5–7은 자리 0–2의 보구)
c = b.clone()                           # 탐색용 복사
c.reseed(7)                             # 앞으로의 운만 바꿈
```

`ce.story_quests(폴더)`는 [라플라스](https://github.com/YeeDochi/Laplace)의 `data/story_quests/`에 있는 메인 스토리 1,334개를 `{(퀘스트 id, phase): 퀘스트}`로 읽습니다.

`ce.servant(id)`는 최대 레벨(성배 없음), 가장 최근에 강화된 스킬 10레벨, 보구 5, 예장 없음으로 채웁니다. 편성에 번호만 적어도 같습니다. Chaldea의 저장 편성 형식을 직접 줄 때는 `skillIds`와 `tdId`를 꼭 적어야 합니다. 빠지면 앱처럼 **스킬과 보구가 없는** 서번트가 됩니다.

전투는 실제 게임처럼 굴러갑니다. 손패를 나눠 주고(서번트 셋이면 세 턴에 15장이 한 번씩), 스타를 카드에 나누고, 대미지 난수·크리티컬·효과 확률을 굴리고, 턴이 끝나면 적이 AI 데이터대로 스킬·공격·보구를 씁니다. 같은 `seed`에 같은 행동이면 결과도 같습니다. 규칙에 어긋난 행동은 `ValueError`이고 전투는 그대로 남습니다.

### 배치

```python
batch = ce.Batch(b, 512, seed=0)        # 512판. 처음부터 각자 다른 운으로 시작 (fresh=False면 b의 지금 상태에서)
while True:
    actions = policy(batch.obs, batch.mask)          # 합법인 번호 하나씩, 쉬는 판은 -1
    obs, mask, result = batch.step(actions)          # result: 0 진행, 1 승리, 2 패배
    batch.reset((result > 0).nonzero()[0])
```

`mask`가 1인 번호는 고를 수 있는 행동입니다. `ce.describe(번호)`가 뜻을 돌려줍니다.

| 번호 | 행동 |
|---|---|
| 0–335 | 카드 석 장의 순서. 칸 0–4는 손패, 5–7은 자리 0–2의 보구. `ce.cards(a, b, c)` |
| 336–416 | 서번트 스킬: 서번트 × 스킬 × 아군 대상 × 선택지 |
| 417–443 | 마스터 스킬: 스킬 × 대상 × 선택지(오더 체인지는 전열 × 후열) |
| 444–449 | 영주: HP 회복 또는 NP 충전 × 아군 |
| 450–455 | 공격할 적 고르기 |
| 456 | 낼 카드가 석 장이 안 될 때 턴 넘기기 |

입력은 이름으로 읽을 수 있습니다. 복사하지 않으므로 느려지지 않습니다.

```python
v = ce.view(batch.obs)
v["enemies"]["hp"]                       # (512, 6)
v["allies"]["skill_cooldown"][:, 0]      # 첫 서번트의 스킬 쿨타임 셋
v["enemies"]["key"], v["survive_turn"]   # 보스인지, 버티면 끝나는 턴
```

`obs`는 전체 값 `GLOBALS`개, 손패 5 × `HAND`, 아직 안 나온 카드 `DECK`칸, 전열 3·적 6·후열 3마다 `UNIT`개와 버프 `BUFFS` × `BUFF`입니다. 각 칸의 뜻은 [SPEC.md](SPEC.md)에 있습니다. 스킬과 보구는 ID로 나오고, 효과는 `ce.SkillBook`에서 찾습니다.

### 데이터에 없어서 추정한 규칙

대미지·버프·카드 효과는 앱의 코드에서 왔지만, 아래는 앱에도 데이터에도 없는 게임 서버 쪽 규칙이라 추정입니다. 실제 전투 기록이 있으면 여기부터 맞춰 보세요.

- 적의 한 턴 행동 횟수(기본 3)를 여러 적이 나누는 방식: `actPriority`로 가중 추첨하고 `minActNum`을 먼저 채움
- 적 AI에서 조건에 맞는 행동이 여럿일 때: 우선순위가 가장 높은 것들 중 `probability` 가중 추첨. 차지가 가득 차면 공격이 보구로 바뀜
- 적의 공격 대상: 타깃 집중 버프(기본 1000)에 비례. 적의 크리티컬 확률은 `criticalRate`에 버프를 곱함
- 스타 분배: 서번트의 스타 집중도(`starAbsorb`)와 집중도 버프는 데이터 값이고, 그 비율로 나눔. 카드에 무작위로 붙는 보너스 50·20·20만 커뮤니티 측정값. 행동 불능인 서번트의 카드는 스타를 받지 않음
- 아군 크리티컬은 카드에 모인 스타만으로 결정
- 오더 체인지나 서번트 교체 뒤에는 카드를 새로 섞어 나눔

지원하지 않는 AI 조건·시점·행동과 빠진 데이터는 전투를 만들 때 경고로 나오고 `b.missing()`으로도 볼 수 있습니다. 적의 행동 횟수를 늘리는 버프와 특정 상대에게만 듣는 타깃 집중은 경고 없이 반영되지 않습니다. 적 AI와 필드 AI를 어떻게 해석했는지는 [SPEC.md](SPEC.md)의 3절에 있습니다. AI가 전투를 끝내면 적이 남아 있어도 승패가 정해집니다.

## 원본과 같은지 확인한 방법

같은 시나리오를 원본 Dart 코드와 이 엔진에 넣고, 적의 공격까지 포함해 매 행동 뒤의 상태 전체(HP, NP, 스타, 모든 버프의 턴·횟수·값, 특성, 카드, 쿨타임, AI)를 비교합니다. 방법은 [tools/oracle/README.md](tools/oracle/README.md)에 있습니다.

```bash
cargo test --release
```

```bash
python tests/test_engine.py
python tests/test_ai.py
python tests/test_python.py
```

`tests/parity.rs`는 원본이 낸 상태의 해시와 비교하는 저장된 시나리오이고, `tests/test_engine.py`는 무작위 대국으로 마스크, 손패, 스타, 배치와 개별 호출의 일치를, `tests/test_ai.py`는 적 AI의 조건과 시점을, `tests/test_python.py`는 파이썬 도우미를 봅니다. 앱에는 손패·주사위·적의 판단이 없으므로, 원본과 비교할 때만 `scripted=True`로 카드·난수·적의 행동을 직접 정합니다. 즉 손패·스타·적의 선택은 원본과 대조한 것이 아닙니다. 속도는 `python tools/bench.py data`로 잽니다.

## 원본과 다른 점, 빠진 것

- 앱이 온라인에서 받는 데이터가 없으면, 앱은 조용히 건너뛰지만 엔진은 `skill 980034 is not in the game data: add it with add_skill` 같은 오류를 냅니다. `python tools/fetch_atlas.py data/atlas [퀘스트.json …]`이 게임 데이터 전체와 준 퀘스트를 훑어 빠진 AI·적 카드·스킬·보구를 Atlas Academy에서 한 번에 받습니다. 데이터를 갱신하거나 새 퀘스트를 쓸 때 다시 돌리면 없는 것만 받습니다. 적의 AI나 카드 데이터가 없으면 오류 대신 경고가 나오고, 그 적은 한 번 때리는 기본 공격만 합니다.
- 오류로 되돌린 행동 뒤에 원본은 몇몇 내부 값(버프 순번 등)을 남기지만 엔진은 전부 되돌립니다.
- 디버그 전용 옵션은 없습니다.
