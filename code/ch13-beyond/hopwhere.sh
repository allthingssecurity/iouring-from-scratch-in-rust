#!/bin/sh
# For each shardhop mode: which SQEs go to io-wq, how many times each
# thread enters the kernel, and the cpuidle driver of this VM.
cd "$(dirname "$0")"
T=$(pwd)/../target/release
echo "cpuidle driver: $(cat /sys/devices/system/cpu/cpuidle/current_driver)"
for m in msgring futex eventfd eventfd-blocking; do
  echo "== shardhop $m 20000"
  sudo bpftrace -q -e '
    tracepoint:io_uring:io_uring_submit_req /comm == "shardhop"/ {
      @submitted[str(args.op_str)] = count(); }
    tracepoint:io_uring:io_uring_queue_async_work /comm == "shardhop"/ {
      @to_io_wq[str(args.op_str)] = count(); }
    tracepoint:io_uring:io_uring_poll_arm /comm == "shardhop"/ {
      @poll_armed[str(args.op_str)] = count(); }
    tracepoint:raw_syscalls:sys_enter /comm == "shardhop"/ {
      @syscalls[args.id] = count(); }' \
    -c "$T/shardhop $m 20000" | grep .
done
