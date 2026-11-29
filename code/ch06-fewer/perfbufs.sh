#!/bin/sh
# Chapter 6: where a 4 KiB page-cache read spends its time, with and
# without registered buffers (perf, top kernel symbols).
cd "$(dirname "$0")"
./build.sh >/dev/null || exit 1
O=$(realpath ../target/release/opcost)
for s in files bufs; do
  echo "== opcost read $s 32"
  sudo perf record -q -o /tmp/ch06-$s.data taskset -c 1 "$O" read $s 32 4000000
  sudo perf report -i /tmp/ch06-$s.data --no-children --sort sym --stdio \
    2>/dev/null | grep -E '^ +[0-9]' | head -12
done
