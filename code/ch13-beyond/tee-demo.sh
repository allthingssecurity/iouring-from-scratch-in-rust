#!/bin/sh
# ringtee copies a 64 MB file to two files through two pipes; check both
# copies, see where the SQEs ran, and compare system calls
# with cat | tee.
cd "$(dirname "$0")"
T=$(pwd)/../target/release
head -c 64M /dev/urandom > ~/tee-src; cat ~/tee-src > /dev/null
$T/ringtee ~/tee-src ~/tee-1 ~/tee-2
cmp ~/tee-src ~/tee-1 && cmp ~/tee-src ~/tee-2 && echo "both copies match"
echo "== where ringtee's SQEs ran"
sudo bpftrace -q -e '
  tracepoint:io_uring:io_uring_submit_req /comm == "ringtee"/ {
    @submitted[str(args.op_str)] = count(); }
  tracepoint:io_uring:io_uring_queue_async_work /comm == "ringtee"/ {
    @to_io_wq[str(args.op_str)] = count(); }' \
  -c "$T/ringtee $HOME/tee-src $HOME/tee-1 $HOME/tee-2" | grep "^@"
echo "== system calls: ringtee"
strace -c -o /tmp/st1 $T/ringtee ~/tee-src ~/tee-1 ~/tee-2 >/dev/null
head -n 6 /tmp/st1
echo "== system calls: cat SRC | tee OUT1 > OUT2 (tee's side)"
cat ~/tee-src | strace -c -o /tmp/st2 tee ~/tee-1 > ~/tee-2
head -n 6 /tmp/st2
rm -f ~/tee-src ~/tee-1 ~/tee-2 /tmp/st1 /tmp/st2
