#!/bin/sh
# PostgreSQL BUG #19725, reduced: buffered reads sent with IOSQE_ASYNC go to
# the unbounded io-wq pool, so a cold cache starts one worker per read.
# 256 reads in flight at most, so at most 256 threads.
cd "$(dirname "$0")"
./build.sh >/dev/null || exit 1
K=$(realpath ../target/release/wrkcount)
trace() { sudo bpftrace -q "$@" | grep -v '^$'; }
for lim in "" "2" "2 4"; do
  echo "=== wrkcount aread 256 1 4096 /var/tmp $lim"
  trace wrkwhy.bt -c "$K aread 256 1 4096 /var/tmp $lim"
done
echo "=== the same reads without IOSQE_ASYNC: whereruns cold, for comparison"
trace paths.bt -c "../target/release/whereruns cold /var/tmp" | grep -E "^cold|to_iowq"
echo "=== is the fix (98bc044d5a53 upstream) in this kernel's changelog?"
zcat /usr/share/doc/linux-*"$(uname -r | sed s/-gcp//)"*/changelog.Debian.gz |
  grep -n -i -E "look up the file before queueing|Upstream stable to v6.18.60" |
  head -3
