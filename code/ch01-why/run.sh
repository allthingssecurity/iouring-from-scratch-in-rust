#!/bin/sh
# Chapter 1: what a syscall costs here, and ucat next to cat under strace.
# realsys.sh, run on its own: PostgreSQL 18 and Redis under strace (needs
# code/db).
cd "$(dirname "$0")"
./build.sh >/dev/null || exit 1
T=../target/release
MD=http://metadata.google.internal/computeMetadata/v1/instance/machine-type
echo "== machine"
curl -s -H "Metadata-Flavor: Google" $MD | sed "s|.*/||"; echo
grep -m1 "model name" /proc/cpuinfo; echo "$(nproc) CPUs, kernel $(uname -r)"
echo "== mitigations (/sys/devices/system/cpu/vulnerabilities)"
V=/sys/devices/system/cpu/vulnerabilities
grep -H . $V/* | sed "s|^$V/||" | grep -v ":Not affected$"
# syscost on CPU 1; cyclictest on CPU 0 records the VM's worst pause.
sudo cyclictest -m -p 99 -t 1 -a 0 -i 1000 -q -D 12 > /tmp/ct.txt &
sleep 1
for i in 1 2 3; do echo "== syscost run $i"; taskset -c 1 $T/syscost; done
wait; echo "cyclictest max pause (us): $(grep -o "Max: *[0-9]*" /tmp/ct.txt)"
head -c 1000000 /dev/urandom > /tmp/ch01.bin
$T/ucat /tmp/ch01.bin | cmp - /tmp/ch01.bin && echo "ucat output identical"
echo "== strace -c cat";  strace -c -o /tmp/s1 cat /tmp/ch01.bin >/dev/null
head -12 /tmp/s1
echo "== strace -c ucat"; strace -c -o /tmp/s2 $T/ucat /tmp/ch01.bin >/dev/null
head -12 /tmp/s2
# The copy loop itself: the last lines before exit.
echo "== strace cat (end)"
strace -e trace=read,write -o /tmp/s3 cat /tmp/ch01.bin >/dev/null
tail -5 /tmp/s3 | sed -e "s/\"[^\"]*\"\.*/\"...\"/"
echo "== strace ucat (setup and end)"
strace -e trace=io_uring_setup,io_uring_enter,write,mmap -o /tmp/s4 \
  $T/ucat /tmp/ch01.bin >/dev/null
grep -A3 io_uring_setup /tmp/s4
tail -5 /tmp/s4 | sed -e "s/\"[^\"]*\"\.*/\"...\"/"
