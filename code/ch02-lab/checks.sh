#!/bin/sh
# What the lab VM is: machine type, kernel, tools, and whether io_uring is
# allowed for everyone (kernel.io_uring_disabled = 0).
MD=http://metadata.google.internal/computeMetadata/v1/instance
echo "machine: $(curl -s -H "Metadata-Flavor: Google" $MD/machine-type |
  sed "s|.*/||"), $(nproc) vCPUs, $(free -m | awk "/Mem:/ {print \$2}") MB"
echo "kernel:  $(uname -r)"
. ~/.cargo/env; rustc --version
echo "liburing-dev $(dpkg-query -W -f "\${Version}" liburing-dev)"
fio --version; strace -V | head -1; bpftrace --version
perf --version; echo "cyclictest $(dpkg-query -W -f "\${Version}" rt-tests)"
sysctl kernel.io_uring_disabled kernel.io_uring_group
