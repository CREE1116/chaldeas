#!/bin/zsh
# trace.sh <chaldea checkout> <flutter> <app dir> <atlas json dir> <scenarios.jsonl> <traces.jsonl>
# Traces scenarios with the original simulator, 6 processes at a time.
set -e
dir=$0:A:h; n=6
cd $1
rm -rf test/app/battle/trace; mkdir -p test/app/battle/trace
sed "s#'../../test_init.dart'#'../../../test_init.dart'#" $dir/trace_test.dart > test/app/battle/trace/trace.dart
for i in {0..$((n-1))}; do
  print "import 'trace.dart';\nvoid main() => trace($i, $n);" > test/app/battle/trace/part${i}_test.dart
done
$2 test --no-pub --concurrency=$n --dart-define=APP_PATH=$3 --dart-define=ATLAS=$4 --dart-define=SCENARIOS=$5 --dart-define=TRACES=$6 test/app/battle/trace > $6.log 2>&1 || { tail -40 $6.log; exit 1 }
tail -1 $6.log
paste -d '\n' $6.{0..$((n-1))} | grep . > $6
rm $6.{0..$((n-1))}
