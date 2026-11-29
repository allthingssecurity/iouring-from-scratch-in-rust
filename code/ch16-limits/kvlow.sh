#!/bin/sh
# Few clients: redis-benchmark with 1, 2 and 4 connections (no pipelining)
# against kvring-threads, kvring-uring-basic, Redis 7.0 (epoll) and
# Dragonfly v2.1 with io_uring and with --force_epoll. Every server runs
# on CPU 1 (Dragonfly with one proactor thread), the client on CPU 0,
# over loopback. cyclictest's worst pause is printed with each run.
# Usage: ./kvlow.sh [RUNS] [REQUESTS]
cd "$(dirname "$0")"
. ../ch02-lab/pause.sh
RUNS=${1:-3}
N=${2:-50000}
./build.sh >/dev/null || exit 1
echo "# $(hostname -s), $(nproc) vCPUs, kernel $(uname -r), $(date -u +%F)"
echo "# name clients run: SET rps p50_ms GET rps p50_ms pause"
T=../target/release
bench() { # $1 = name, $2 = port
  for c in 1 2 4; do
    for i in $(seq 1 $RUNS); do
      redis-cli -p $2 FLUSHALL >/dev/null
      pause_start
      r=$(taskset -c 0 redis-benchmark -p $2 -t set,get -n $N -c $c \
          -r 100000 -q | tr "\r" "\n" | grep "per second" |
          sed -E "s/: ([0-9.]+) requests per second, p50=([0-9.]+) msec/ \1 \2/")
      echo "$1 c=$c run $i:" $r "pause" $(pause_stop)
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
start 6401 $T/kvring-threads 127.0.0.1:6401
bench kvring-threads 6401; kill $SRV; wait $SRV 2>/dev/null
start 6400 $T/kvring-uring-basic 127.0.0.1:6400
bench kvring-uring-basic 6400; kill $SRV; wait $SRV 2>/dev/null
sudo systemctl start redis-server
sudo taskset -apc 1 $(pidof redis-server) >/dev/null
sleep 1; bench redis 6379; sudo systemctl stop redis-server
DF="dragonfly --dir /tmp --dbfilename= --proactor_threads 1 --logtostderr"
start 6402 $DF --port 6402
engine() { grep -i -m2 "epoll\|uring" /tmp/ch16-srv.log | cut -c1-110; }
engine; bench dragonfly-uring 6402; kill $SRV; wait $SRV 2>/dev/null
start 6403 $DF --port 6403 --force_epoll
engine; bench dragonfly-epoll 6403; kill $SRV; wait $SRV 2>/dev/null
