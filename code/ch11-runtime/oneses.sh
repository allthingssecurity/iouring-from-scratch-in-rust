#!/bin/sh
# Chapter 11, one session: kvring-epoll, kvring-uring and kvring-rt (final
# settings) interleaved, so lab drift between sessions cannot pass as a
# difference between servers. Each round runs bench.sh once per server in
# the order epoll, uring, rt, over every shape (or the shapes given), and
# appends to $OUT/TAG-NAME.txt with the round number as run=.
# One locked group per call (3 rounds of all shapes take about 17 minutes).
# SERVERS (servers.sh names) and TAG (file prefix) change what runs.
# Usage: CLIENT=10.128.0.20 nohup ./oneses.sh FIRST LAST [CONNS] [PIPES] &
cd "$(dirname "$0")"
: "${CLIENT:?set CLIENT to the client VM internal IP}"
export CLIENT OUT=${OUT:-$HOME/ch11-out}; mkdir -p $OUT
FIRST=${1:?usage: oneses.sh FIRST LAST}; LAST=${2:?}
CONNS=${3:-"50 500 5000"}; PIPES=${4:-"1 16"}
SERVERS=${SERVERS:-"epoll uring rt"}; TAG=${TAG:-oneses}
flock -o $HOME/.vm.lock sh -c "./build.sh > $OUT/build-oneses.txt 2>&1 &&
  ../ch10-server/build.sh >> $OUT/build-oneses.txt 2>&1 &&
  for r in \$(seq $FIRST $LAST); do for s in $SERVERS; do
    ../ch10-server/bench.sh \$s 1 \"$CONNS\" \"$PIPES\" |
      sed \"s/ run=1 / run=\$r /\" >> $OUT/$TAG-\$s.txt
    echo \"done round \$r \$s \$(date -u +%T)\" >> $OUT/progress.txt
  done; done"
