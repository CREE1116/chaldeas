# 원본과 대조하기

엔진의 정답은 Chaldea 앱의 Dart 코드 자체입니다. 필요한 것: Chaldea 체크아웃(커밋 `c520393d981e58762786d802c998c43e5ee61b2e`), Flutter 3.50.3, 게임 데이터.

1. 체크아웃에 `git apply cache.patch`: 온라인에서만 받는 데이터(AI, 스킬 등)를 `ATLAS` 폴더의 JSON에서 읽게 합니다.
2. 시나리오 만들기: `python3 tools/scenarios.py data <play|func|ai|enemy> <개수> <시드> <atlas 폴더> [퀘스트.json …] > s.jsonl`
3. 원본 실행: `tools/oracle/trace.sh <체크아웃> <flutter> <앱 폴더> <atlas 폴더> <s.jsonl 절대경로> <t.jsonl 절대경로>`
   (앱 폴더 안 `game/`에 게임 데이터가 있어야 합니다.)
4. 비교: `ATLAS=<atlas 폴더> cargo run --release --example trace data s.jsonl t.jsonl [tests/parity.jsonl]`

3번의 atlas 폴더는 4번과 같은 내용이어야 합니다. 나중에 파일이 늘면 원본이 몰랐던 스킬을 엔진만 알게 됩니다.

`trace`와 `tests/parity.rs`는 시나리오에 `"scripted": true`를 넣습니다. 앱에는 손패, 주사위, 적의 판단이 없어서, 비교할 때는 카드·난수·적의 행동을 시나리오가 정합니다.
