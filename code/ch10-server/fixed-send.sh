#!/bin/sh
# Does a plain IORING_OP_SEND accept a registered buffer on this kernel?
# kvring-uring --fixed sets IORING_RECVSEND_FIXED_BUF on IORING_OP_SEND.
cd "$(dirname "$0")"
./build.sh >/dev/null || exit 1
../target/release/kvring-uring 127.0.0.1:6397 -t 1 --fixed 2>/tmp/fx.log &
sleep 1
redis-cli -p 6397 PING
kill $!; uname -r; cat /tmp/fx.log
