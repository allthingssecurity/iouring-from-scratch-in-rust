#!/bin/sh
# Where do qcp-sync and qcp-uring spend their time copying 256 MB from the
# page cache to /dev/null in 128 KiB blocks? perf samples (cpu-clock).
cd "$(dirname "$0")"
T=$(pwd)/../target/release
head -c 256M /dev/urandom > ~/qcp-src; cat ~/qcp-src > /dev/null
for p in qcp-sync qcp-uring; do
  echo "== $p"
  sudo perf record -q -e cpu-clock -o /tmp/perf.$p -- \
    taskset -c 1 $T/$p ~/qcp-src /dev/null 128 8 2>/dev/null
  sudo perf report -i /tmp/perf.$p --stdio --sort sym 2>/dev/null |
    grep -v "^#" | grep . | head -12
done
rm -f ~/qcp-src
