#!/bin/sh
# Chapter 4: completions out of order, CQ overflow, short reads and
# -EAGAIN, the use-after-free a naive API allows, and ownring.
cd "$(dirname "$0")"
./build.sh || exit 1
./files.sh
T=../target/release
echo "# $(hostname), kernel $(uname -r), $(date -u +%F)"
for i in 1 2 3; do echo "== ooorder run $i"
  $T/ooorder /var/tmp/ch04-cold.bin /tmp/ch04-warm.bin; done
echo "== cqflood"; $T/cqflood
echo "== cqflood mass 1000000"; $T/cqflood mass 1000000
echo "== shortread (read_ahead_kb $(cat /sys/block/sda/queue/read_ahead_kb))"
$T/shortread /tmp/ch04-short.bin
echo "== uafdemo"; $T/uafdemo
echo "== uafdemo crash"; $T/uafdemo crash; echo "exit status $?"
echo "== ownread"; $T/ownread
echo "== ownfail (must not compile)"
(cd ownfail && cargo build -q --release 2>&1 | sed -n '/^error/,/^$/p')
