#!/bin/sh
# Linux audit: a file watch and a connect rule (both work at system-call
# exit) against the plain and the io_uring run, then audit's own io_uring
# rule list (-a always,io_uring). Removes the rules, turns audit off and
# stops auditd at the end, so later benchmarks on the VM pay nothing for it.
cd "$(dirname "$0")"
./build.sh >/dev/null || exit 1
echo "# $(hostname -s), $(nproc) vCPUs, kernel $(uname -r), $(date -u +%F)"
F=$(realpath ../target/release/ringfetch)
S=/tmp/ch15-secret.txt
echo "kvring admin token: 7f3a-not-a-real-token" > $S
dpkg -s auditd >/dev/null 2>&1 ||
  sudo DEBIAN_FRONTEND=noninteractive apt-get install -y -qq auditd >/dev/null
cleanup() {
  sudo auditctl -D >/dev/null; sudo auditctl -e 0 >/dev/null
  sudo systemctl disable --now auditd >/dev/null 2>&1
}
trap cleanup EXIT
trap "exit 1" INT TERM
sudo systemctl start auditd; sudo auditctl -e 1 >/dev/null
auditctl -v 2>/dev/null || sudo auditctl -v
sudo auditctl -D >/dev/null
sudo auditctl -w $S -p r -k ch15-watch
sudo auditctl -a always,exit -F arch=b64 -S connect -F a2=16 -k ch15-conn
sudo auditctl -l
report() { # $1 = key; events by ringfetch since $START
  sleep 1
  ev=$(sudo ausearch --input-logs -k "$1" -x "$F" --start $START \
       --format text 2>/dev/null | grep -v "^<no matches" | sed "s#$F#ringfetch#")
  echo "key $1: $(echo "$ev" | grep -c .) events"
  echo "$ev" | grep . | sed "s/^/  /"
}
START="$(date +%m/%d/%y) $(date +%T)"
echo "== plain system calls"
$F --plain $S 22 >/dev/null
report ch15-watch; report ch15-conn
sudo auditctl -D >/dev/null
sudo auditctl -w $S -p r -k ch15-watch2
sudo auditctl -a always,exit -F arch=b64 -S connect -F a2=16 -k ch15-conn2
START="$(date +%m/%d/%y) $(date +%T)"
echo "== through io_uring"
$F $S 22 >/dev/null
report ch15-watch2; report ch15-conn2
echo "== audit's io_uring list: -a always,io_uring -S openat -S connect"
sudo auditctl -D >/dev/null
sudo auditctl -a always,io_uring -S openat -S connect -k ch15-uring ||
  sudo auditctl -a always,io_uring -U openat -U connect -k ch15-uring
sudo auditctl -l
START="$(date +%m/%d/%y) $(date +%T)"
$F $S 22 >/dev/null
sleep 1
sudo ausearch --input-logs -k ch15-uring --start $START -i 2>/dev/null | grep -E "^type=(URINGOP|PATH|SOCKADDR)" |
  sed "s#$F#ringfetch#" | cut -c1-220
