#!/bin/sh
# Do the hooks see work on both CPUs? quietread pinned to CPU 0, then 1,
# counted by an io_uring tracepoint, the per-syscall tracepoint and a kprobe.
cd "$(dirname "$0")"
D=$HOME/ch14tmp; mkdir -p $D; F=$D/ch14.dat
head -c 16777216 /dev/urandom > $F; cat $F > /dev/null
for cpu in 0 1; do
  printf '#!/bin/sh\nexec taskset -c %s ../target/release/quietread %s\n' \
    $cpu $F > /tmp/ch14-run.sh; chmod +x /tmp/ch14-run.sh
  echo "== quietread pinned to CPU $cpu"
  sudo bpftrace -q -e '
    tracepoint:io_uring:io_uring_submit_req /comm == "quietread"/
      { @submit_req[cpu] = count(); }
    tracepoint:io_uring:io_uring_complete /comm == "quietread"/
      { @complete[cpu] = count(); }
    tracepoint:syscalls:sys_enter_io_uring_enter /comm == "quietread"/
      { @sys_enter_io_uring_enter[cpu] = count(); }
    kprobe:__x64_sys_io_uring_enter /comm == "quietread"/
      { @kprobe_io_uring_enter[cpu] = count(); }' -c "/bin/sh /tmp/ch14-run.sh" |
    grep '^@' | sed 's/^/  /'
done
rm -f $F /tmp/ch14-run.sh
