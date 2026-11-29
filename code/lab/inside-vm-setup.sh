#!/bin/sh
# Runs inside the lab VM: swap for the Rust compiler on a 1 GB machine, then
# the tools the book uses: Rust, liburing for the C comparisons, fio, perf,
# strace and bpftrace to watch what the kernel does.
set -e
if ! swapon --show | grep -q /swapfile; then
  sudo fallocate -l 2G /swapfile && sudo chmod 600 /swapfile
  sudo mkswap /swapfile >/dev/null && sudo swapon /swapfile
  echo '/swapfile none swap sw 0 0' | sudo tee -a /etc/fstab >/dev/null
fi
export DEBIAN_FRONTEND=noninteractive
sudo apt-get update -qq
sudo DEBIAN_FRONTEND=noninteractive apt-get install -y -qq \
  build-essential pkg-config git liburing-dev fio strace bpftrace \
  linux-tools-common "linux-tools-$(uname -r)" sysstat jq python3 rt-tests >/dev/null 2>&1 ||
sudo DEBIAN_FRONTEND=noninteractive apt-get install -y -qq \
  build-essential pkg-config git liburing-dev fio strace bpftrace \
  linux-tools-common sysstat jq python3 rt-tests >/dev/null
if [ ! -x ~/.cargo/bin/rustup ]; then
  curl -sSf https://sh.rustup.rs | sh -s -- -y -q --profile minimal
fi
. ~/.cargo/env
echo "kernel $(uname -r)"
rustc --version; cargo --version
dpkg -s liburing-dev | grep -E "^Version"
fio --version; strace -V | head -1; bpftrace --version
perf --version 2>/dev/null || echo "perf: not available for $(uname -r)"
sysctl kernel.io_uring_disabled kernel.io_uring_group 2>/dev/null || true
