#!/bin/sh
# Run super-demo.sh N times; count the runs whose "stop" got its reply, and
# print the whole output of any run that didn't.
cd "$(dirname "$0")"
N=${1:-5}; ok=0
for i in $(seq $N); do
  out=$(./super-demo.sh 2>&1)
  if echo "$out" | grep -q "^stopping"; then ok=$((ok + 1))
  else echo "== run $i without a reply:"; echo "$out" | grep -v "^ \|^%\|^-"; fi
done
echo "$ok of $N runs answered stop"
