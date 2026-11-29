#!/bin/sh
# Chapter 3: build rawring, check its layout against the C header, run it,
# watch it with bpftrace, show the spin bug and what the barriers compile
# to, then compare its cost and size with the io-uring crate.
cd "$(dirname "$0")"
./build.sh > /dev/null || exit 1
T=../target/release
echo "# $(hostname -s), $(nproc) vCPUs, kernel $(uname -r), $(date -u +%F)"
echo "== layout: rawring vs <linux/io_uring.h>"
$T/rawring layout > /tmp/ch03-rs.txt; $T/ringlayout > /tmp/ch03-c.txt
cat /tmp/ch03-c.txt
diff /tmp/ch03-rs.txt /tmp/ch03-c.txt && echo "identical"
echo "== rawring /etc/os-release"
$T/rawring /etc/os-release
echo "== spinbug"
$T/spinbug atomic
$T/spinbug plain
echo "== spin_plain in the spinbug binary"
objdump -d --no-show-raw-insn $T/spinbug | awk '/spin_plain.*>:$/,/^$/' | grep -v int3
echo "== ordasm"
./ordasm.sh
echo "== trace"
./trace.sh
echo "== loc"
./loc.sh
