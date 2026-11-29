#!/bin/sh
# An AppArmor profile that denies reading the secret and creating TCP
# sockets. The LSM checks run inside the operations themselves, so they
# hold for io_uring's OPENAT and SOCKET as for openat() and socket().
cd "$(dirname "$0")"
./build.sh >/dev/null || exit 1
echo "# $(hostname -s), $(nproc) vCPUs, kernel $(uname -r), $(date -u +%F)"
S=/tmp/ch15-secret.txt
echo "kvring admin token: 7f3a-not-a-real-token" > $S
echo "nothing secret here" > /tmp/ch15-public.txt
sudo install -D -m 755 ../target/release/ringfetch /tmp/ch15/ringfetch
F=/tmp/ch15/ringfetch
cleanup() { sudo apparmor_parser -R ringfetch.apparmor 2>/dev/null; }
trap cleanup EXIT
trap "exit 1" INT TERM
cat ringfetch.apparmor
sudo apparmor_parser -r ringfetch.apparmor || exit 1
echo "== public file, through io_uring"
$F /tmp/ch15-public.txt 22
echo "== secret file, through io_uring"
$F $S 22
echo "== secret file, plain system calls"
$F --plain $S 22
echo "== kernel log"
sudo dmesg | grep 'apparmor="DENIED"' | grep ch15-ringfetch | tail -3 |
  sed 's/^\[[^]]*\] //' | cut -c1-200
