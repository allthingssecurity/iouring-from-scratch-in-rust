#!/bin/sh
# Chapter 9, every experiment in the order the chapter quotes it. Each step
# is a script of its own; on a shared VM run them one at a time. Needs a
# second disk mounted at /mnt/fast (section 9.2 says how) and PostgreSQL 18
# (../db/install.sh).
set -e
cd "$(dirname "$0")"
F=/mnt/fast/ch09
./build.sh
./disk-fio.sh "$HOME/ch09data" 3 15      # the free 30 GB pd-standard
./disk-fio.sh $F 3 15                    # the 100 GB pd-balanced
./disk-fio.sh "$HOME/ch09data" 5 15 qd1  # the row that moved: depth 1
./disk-long.sh $F 120
./disk-long.sh "$HOME/ch09data" 120
./pg-setup.sh                            # 4 GB table, pgbench scale 50
./pg-scan.sh 3 io_method=sync io_method=worker io_method=io_uring \
  io_method=sync,debug_io_direct=data io_method=worker,debug_io_direct=data \
  io_method=io_uring,debug_io_direct=data \
  io_method=io_uring,debug_io_direct=data,effective_io_concurrency=1
for m in sync worker io_uring; do ./pg-look.sh io_method=$m; done
./ucp-check.sh
[ -f $F/src.dat ] || head -c 2147483648 /dev/urandom > $F/src.dat
./copy-bench.sh $F/src.dat $F/out 3 cp rsync fio "ucp -q 1" "ucp -q 8"
./copy-bench.sh $F/src.dat $F/out 3 "ucp -q 8" "ucp -q 8 --direct" \
  "ucp -q 8 --direct --fixed" "ucp -q 32 --direct --fixed" \
  "ucp -q 8 --nolink" "ucp -q 8 --splice"
./copy-diag.sh $F/src.dat $F/out cp "ucp -q 1" "ucp -q 8" \
  "ucp -q 8 --noalloc" "ucp -q 8 --direct"
head -c 1610612736 /dev/urandom > /dev/shm/ch09src.dat
./copy-bench.sh /dev/shm/ch09src.dat /dev/shm/ch09out 3 cp rsync \
  "ucp -q 1" "ucp -q 8" "ucp -q 8 --nolink" "ucp -q 8 --splice"
rm -rf /dev/shm/ch09src.dat /dev/shm/ch09out
./pgbench-max.sh 20 3
./basebackup.sh 3 cp "ucp -q 8" "ucp -q 8 --direct --fixed" pg_basebackup
./polite.sh 30 500 3 none cp cp-idle "ucp -q 8 --direct" \
  "ucp -q 2 -b 256 --direct --rate 50" "ucp -q 1 -b 256 --direct --rate 20"
./polite.sh 30 500 3 "ucp -q 2 -b 256 --direct" \
  "ucp -q 8 --direct --rate 50" "ucp -q 2 -b 256 --direct --rate 50"
# the budgets again, five rounds with the copiers interleaved
ROUNDS=1 ./polite.sh 30 500 5 none "ucp -q 1 -b 256 --direct --rate 20" \
  "ucp -q 2 -b 256 --direct --rate 50" "ucp -q 2 -b 256 --direct"
