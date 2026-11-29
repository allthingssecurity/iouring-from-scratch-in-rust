#!/bin/sh
# Test files. The cold file is written for real (fsync'ed): O_DIRECT reads
# of a sparse or fallocated file would return zeros without any disk I/O.
[ -f /var/tmp/ch04-cold.bin ] ||
  dd if=/dev/urandom of=/var/tmp/ch04-cold.bin bs=1M count=64 conv=fsync \
    status=none
[ -f /tmp/ch04-warm.bin ] || head -c 1048576 /dev/urandom > /tmp/ch04-warm.bin
[ -f /tmp/ch04-short.bin ] || head -c 4194304 /dev/urandom > /tmp/ch04-short.bin
cat /tmp/ch04-warm.bin > /dev/null # into the page cache
