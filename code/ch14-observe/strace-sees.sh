#!/bin/sh
# What strace sees of the same 64 MiB read done four ways, next to what the
# io_uring tracepoints see.
cd "$(dirname "$0")"
T=../target/release
D=$HOME/ch14tmp; mkdir -p $D; F=$D/ch14.dat
head -c 67108864 /dev/urandom > $F
cat $F > /dev/null # from the page cache: we count calls, not disk time
for cmd in "cat $F" "$T/ucp -q 8 -b 64 $F $D/ch14.copy" \
           "$T/quietread $F" "$T/quietread --sqpoll $F"; do
  echo "== strace -f -c $cmd"
  strace -f -c -S calls -o /tmp/ch14-strace $cmd > /dev/null
  # the five busiest system calls, and the total
  sed -n '3,7p' /tmp/ch14-strace | awk '{print "  " $4, $NF}'
  tail -1 /tmp/ch14-strace | awk '{print "  " $4, "calls in all"}'
  echo "-- the io_uring tracepoints, for the same command"
  printf '#!/bin/sh\nexec %s > /dev/null\n' "$cmd" > /tmp/ch14-run.sh
  chmod +x /tmp/ch14-run.sh
  sudo bpftrace -q -e '
    tracepoint:io_uring:io_uring_submit_req { @sqes[comm] = count(); }
    tracepoint:io_uring:io_uring_complete { @cqes = count(); }' \
    -c "/bin/sh /tmp/ch14-run.sh" 2>&1 | grep -v '^$' | sed 's/^/  /'
done
sudo rm -f $F $D/ch14.copy /tmp/ch14-run.sh
