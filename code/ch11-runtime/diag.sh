#!/bin/sh
# Runs on the server VM: tail latency at 5,000 connections and pipeline 16,
# one run per server command line, with the server's own counters (each
# prints them when its last client leaves).
# Usage: CLIENT=10.128.0.20 [N=requests] ./diag.sh "PROGRAM OPTIONS" ...
#   e.g. ./diag.sh "kvring-rt" "kvring-rt --bufs 8192" "kvring-uring"
cd "$(dirname "$0")"
: "${CLIENT:?set CLIENT to the client VM internal IP}"
N=${N:-3000000}; C=${C:-5000}
ME=$(hostname -I | awk '{print $1}')
SSH="ssh -i $HOME/.ssh/bench_ed25519 -o BatchMode=yes $CLIENT"
ulimit -n 65536
for v in "$@"; do
  set -- $v; prog=$1; shift
  ../target/release/$prog 0.0.0.0:6398 -t 2 "$@" >/dev/null 2>/tmp/diag.log &
  PID=$!; sleep 0.5
  echo "== $v, $C connections, $N requests"
  nstat -n # reset nstat's history, so the next call prints the run's delta
  $SSH "./bench-client.sh $ME 6398 $C 16 $N" | cut -d, -f1,2,5,7,8
  nstat -z TcpExtListenOverflows TcpExtListenDrops TcpExtTCPReqQFullDrop \
    TcpExtSyncookiesSent TcpRetransSegs | grep -v "^#" | tr -s " " |
    tr "\n" " "; echo
  kill $PID; wait $PID 2>/dev/null
  grep -E "Counters|Stats" /tmp/diag.log | tail -2 | cut -c1-150
done
