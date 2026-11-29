#!/bin/sh
# Chapter 5: where the kernel runs each kind of request, how many io-wq
# workers it starts, and what limiting them does. Needs sudo (bpftrace).
cd "$(dirname "$0")"
./build.sh >/dev/null || exit 1
./fs-setup.sh >/dev/null
W=$(realpath ../target/release/whereruns)
K=$(realpath ../target/release/wrkcount)
trace() { sudo bpftrace -q "$@" | grep -v '^$'; }
# Worst scheduling pause of the VM while a measurement runs (CPU 0).
pause() {
  sudo cyclictest -m -p 99 -t 1 -a 0 -i 1000 -q -D "$1" |
    awk '/Max:/ {print "  cyclictest max pause:", $NF, "us"}'
}

echo "## 1. Where each request ran (paths.bt), ext4 = /var/tmp"
for c in cached cold direct async write fsync pipe socket sockasync; do
  echo "=== $c"; trace paths.bt -c "$W $c /var/tmp"
done
for d in /dev/shm /mnt/ch05xfs; do
  for c in cached cold write write; do
    echo "=== $c in $d"; trace paths.bt -c "$W $c $d"
  done
done

echo "## 2. Workers for 256 requests in flight (wrkwhy.bt)"
for a in "write 256 256 65536 /var/tmp" "write 256 256 65536 /mnt/ch05xfs" \
  "write 256 256 65536 /dev/shm" "write 256 1 65536 /var/tmp" \
  "write 256 1 65536 /mnt/ch05xfs" \
  "fsync 256 256 4096 /var/tmp" "recv 256 1 64 /var/tmp"; do
  echo "=== wrkcount $a"; trace wrkwhy.bt -c "$K $a"
done

echo "## 3. Limit the bounded workers: 256 fsyncs on ext4, 3 runs each"
# bpftrace -c ran wrkcount as root above; give its files back to us.
sudo chown -R "$(id -u):$(id -g)" /var/tmp/ch05w
for m in 1 2 4 8 16 64 256; do
  for r in 1 2 3; do
    pause 2 & sleep 0.2
    $K fsync 256 256 4096 /var/tmp "$m" | tail -1
    wait
  done
done
