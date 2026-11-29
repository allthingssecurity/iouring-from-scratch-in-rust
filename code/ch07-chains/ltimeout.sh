#!/bin/sh
# Run deadlines under ltimeout.bt to see when each linked timeout is armed.
cd "$(dirname "$0")"
./build.sh >/dev/null || exit 1
sudo bpftrace ltimeout.bt > /tmp/ch07-lt.txt 2>&1 &
sleep 3
../target/release/deadlines >/dev/null
sleep 1
sudo pkill -INT -x bpftrace; sleep 1
cat /tmp/ch07-lt.txt
