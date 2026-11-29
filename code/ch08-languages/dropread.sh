#!/bin/sh
# Run each dropread program under bpftrace and print its SQEs and CQEs.
cd "$(dirname "$0")"
T=../target/release
for p in dropread-tokio dropread-monoio dropread-compio; do
  echo "== $p"
  sudo bpftrace -q dropread.bt -c "$T/$p"
done
