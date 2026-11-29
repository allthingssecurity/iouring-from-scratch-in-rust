#!/bin/sh
# IORING_REGISTER_RESTRICTIONS on one ring (ringfence), and Linux 7.0's
# per-task restrictions on every ring a program creates (ringjail).
cd "$(dirname "$0")"
./build.sh >/dev/null || exit 1
echo "# $(hostname -s), $(nproc) vCPUs, kernel $(uname -r), $(date -u +%F)"
T=../target/release
S=/tmp/ch15-secret.txt
echo "kvring admin token: 7f3a-not-a-real-token" > $S
echo "== ringfence"; $T/ringfence
echo "== ringfence --sqe-only"; $T/ringfence --sqe-only
echo "== ringjail ringfetch (io_uring)"; $T/ringjail $T/ringfetch $S 22
echo "== ringjail ringfetch --plain"; $T/ringjail $T/ringfetch --plain $S 22
echo "== ringjail sh -c ringprobe: a child of a child"
$T/ringjail sh -c "$T/ringprobe; $T/ringfetch $S 22"
