#!/bin/sh
# Durable SETs at 1, 8, 32 and 128 clients, RUNS runs, configs interleaved
# (run 1 of all, then run 2...), each on a fresh log in DIR, as chapter 12's
# bench.sh. Prints SETs/s, p50, p99, records per commit, the server's CPU
# time per SET and cyclictest's worst pause on CPU 0 during the run.
# Usage: commit.sh DIR RUNS CONFIG...   (CONFIG: see servers.sh)
cd "$(dirname "$0")"
DIR=${1:?usage: commit.sh DIR RUNS CONFIG...}; RUNS=$2; shift 2
D=$DIR/ch17-commit
. ./servers.sh
for run in $(seq 1 $RUNS); do
  for c in 1 8 32 128; do
    case $c in 1) n=2000;; 8) n=10000;; 32) n=30000;; *) n=60000;; esac
    for cfg in "$@"; do
      start $cfg
      sudo cyclictest -m -p 99 -t 1 -a 0 -i 1000 -q -D 600 >$D/ct.txt &
      CT=$!; sleep 0.2
      t0=$(ticks)
      res=$(redis-benchmark -p $PORT -t set -n $n -c $c -r 100000 --csv |
        grep -v '"test"' | tr -d '"')
      t1=$(ticks)
      sudo pkill -INT -x cyclictest; wait $CT 2>/dev/null
      ct=$(grep -o "Max: *[0-9]*" $D/ct.txt | awk '{print $2}')
      st=$(redis-cli -p $PORT aofstats 2>/dev/null)
      echo "$res" | awk -F, -v cfg=$cfg -v c=$c -v run=$run -v st="$st" \
        -v cpu=$((t1 - t0)) -v n=$n -v ct=$ct '
        { line = sprintf("%-10s c=%-3d run %d: %9s SET/s, p50 %7s ms," \
            " p99 %7s ms", cfg, c, run, $2, $5, $7) }
        END { split(st, a, " ")
              if (a[1] == "commits" && a[2] > 0)
                line = line sprintf(", %.1f per commit", a[4] / a[2])
              printf "%s, cpu %.1f us/SET, pause %s us\n", line,
                cpu * 10000 / n, ct }'
      stop $cfg
    done
  done
done
rm -rf $D
