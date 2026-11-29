#!/bin/sh
# Where do smallio's operations run? Count io_uring's submit and io-wq
# hand-off tracepoints during a read run and a write run.
cd "$(dirname "$0")"
./build.sh >/dev/null || exit 1
echo "# $(hostname -s), $(nproc) vCPUs, kernel $(uname -r), $(date -u +%F)"
T=$(realpath ../target/release)
F=/var/tmp/ch16-256m.bin
cat $F > /dev/null
for args in "read $F 20000" "write /var/tmp/ch16-small.out 20000" \
            "write /dev/shm/ch16-small.out 20000"; do
  echo "== smallio $args"
  sudo bpftrace -q -e '
    tracepoint:io_uring:io_uring_submit_req /pid == cpid/ { @submitted = count(); }
    tracepoint:io_uring:io_uring_queue_async_work /pid == cpid/ {
      @to_io_wq = count(); }' -c "$T/smallio $args" | grep -v "^$"
done
sudo rm -f /var/tmp/ch16-small.out /dev/shm/ch16-small.out
