#!/bin/sh
# System calls per request with one client: count the server's system calls
# (by number) while kvping sends GETs on one connection for 2 seconds.
# x86_64 numbers: 44 sendto, 45 recvfrom (what std uses on a TcpStream),
# 426 io_uring_enter.
cd "$(dirname "$0")"
./build.sh >/dev/null || exit 1
echo "# $(hostname -s), $(nproc) vCPUs, kernel $(uname -r), $(date -u +%F)"
T=../target/release
for srv in kvring-threads kvring-uring-basic; do
  taskset -c 1 $T/$srv 127.0.0.1:6401 2>/dev/null &
  SRV=$!
  sleep 0.5
  echo "== $srv"
  sudo bpftrace -q -e "tracepoint:raw_syscalls:sys_enter /pid == $SRV/ {
      @calls[args.id] = count(); }
    interval:s:6 { exit(); }" > /tmp/ch16-sys.txt &
  BT=$!
  sleep 2.5 # bpftrace needs a moment to attach
  taskset -c 0 $T/kvping 6401 1 2
  wait $BT
  grep -v "^$" /tmp/ch16-sys.txt
  kill $SRV; wait $SRV 2>/dev/null
done
