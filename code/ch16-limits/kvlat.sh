#!/bin/sh
# Few clients, measured by round-trip time: kvping with 1, 2 and 4
# connections, each sending one GET and waiting for the reply (no pipelining),
# against kvring-threads, kvring-uring-basic, Redis 7.0 (epoll) and
# Dragonfly v2.1 with io_uring and with --force_epoll. Every server runs
# on CPU 1 (Dragonfly with one proactor thread), the client on CPU 0,
# over loopback. cyclictest's worst pause is printed with each run.
# Usage: ./kvlat.sh [RUNS] [SECONDS] [ONLY]   (ONLY: run one server by name)
cd "$(dirname "$0")"
. ../ch02-lab/pause.sh
RUNS=${1:-5}
SECS=${2:-3}
ONLY=$3
want() { [ -z "$ONLY" ] || [ "$ONLY" = "$1" ]; }
./build.sh >/dev/null || exit 1
echo "# $(hostname -s), $(nproc) vCPUs, kernel $(uname -r), $(date -u +%F)"
echo "# name clients run: GET req/s and round-trip percentiles, pause"
T=../target/release
bench() { # $1 = name, $2 = port
  for c in 1 2 4; do
    for i in $(seq 1 $RUNS); do
      pause_start
      r=$(taskset -c 0 $T/kvping $2 $c $SECS)
      echo "$1 c=$c run $i: $r pause $(pause_stop)"
    done
  done
}
start() { # $1 = port, rest = command; waits until it answers PING
  P=$1; shift
  taskset -c 1 "$@" > /tmp/ch16-srv.log 2>&1 &
  SRV=$!
  for i in $(seq 1 50); do
    redis-cli -p $P PING 2>/dev/null | grep -q PONG && return; sleep 0.1
  done
  echo "server on $P did not start"; cat /tmp/ch16-srv.log
}
if want kvring-threads; then
  start 6401 $T/kvring-threads 127.0.0.1:6401
  bench kvring-threads 6401; kill $SRV; wait $SRV 2>/dev/null
fi
if want kvring-uring-basic; then
  start 6400 $T/kvring-uring-basic 127.0.0.1:6400
  bench kvring-uring-basic 6400; kill $SRV; wait $SRV 2>/dev/null
fi
if want redis; then
  sudo systemctl start redis-server
  sudo taskset -apc 1 $(pidof redis-server) >/dev/null
  sleep 1; bench redis 6379; sudo systemctl stop redis-server
fi
DF="dragonfly --dir /tmp --dbfilename= --proactor_threads 1 --logtostderr"
engine() { grep -i -m2 "epoll\|uring" /tmp/ch16-srv.log | cut -c1-110; }
if want dragonfly-uring; then
  start 6402 $DF --port 6402
  engine; bench dragonfly-uring 6402; kill $SRV; wait $SRV 2>/dev/null
fi
if want dragonfly-epoll; then
  start 6403 $DF --port 6403 --force_epoll
  engine; bench dragonfly-epoll 6403; kill $SRV; wait $SRV 2>/dev/null
fi
