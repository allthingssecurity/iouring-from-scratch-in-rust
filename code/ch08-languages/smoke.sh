#!/bin/sh
# Copy a 64 MiB file with every version and check the copies are identical.
cd "$(dirname "$0")"
T=../target/release
head -c 64M /dev/urandom > /dev/shm/qcp-src
head -c 1000001 /dev/urandom > /dev/shm/qcp-odd # not a multiple of a block
for p in qcp-sync qcp-uring qcp-rustix qcp-c qcp-tokio qcp-monoio qcp-compio
do
  for f in qcp-src qcp-odd; do
    rm -f /dev/shm/qcp-dst
    $T/$p /dev/shm/$f /dev/shm/qcp-dst 128 8 || echo "$p failed on $f"
    cmp -s /dev/shm/$f /dev/shm/qcp-dst && r=ok || r=DIFFERENT
    echo "$p $f $r"
  done
done
rm -f /dev/shm/qcp-*
