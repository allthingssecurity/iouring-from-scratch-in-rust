#!/bin/sh
# Runs inside the client VM: redis-benchmark (Ubuntu's redis-tools) and
# memtier_benchmark built from a pinned tag (it is not in Ubuntu's archive).
set -e
MEMTIER_TAG=2.5.2
sudo DEBIAN_FRONTEND=noninteractive apt-get install -y -qq redis-tools \
  autoconf automake libtool libpcre3-dev libevent-dev libssl-dev zlib1g-dev \
  >/dev/null
if ! memtier_benchmark --version 2>/dev/null | grep -q "$MEMTIER_TAG"; then
  rm -rf /tmp/memtier
  git clone -q --depth 1 --branch "$MEMTIER_TAG" \
    https://github.com/RedisLabs/memtier_benchmark.git /tmp/memtier
  (cd /tmp/memtier && autoreconf -ivf >/dev/null 2>&1 && ./configure -q &&
    make -s -j2 >/dev/null && sudo make -s install >/dev/null)
fi
# 5,000 connections need 5,000 descriptors and local ports.
echo "* soft nofile 65536" | sudo tee /etc/security/limits.d/90-nofile.conf
echo "* hard nofile 65536" | sudo tee -a /etc/security/limits.d/90-nofile.conf
# Each 5,000-connection test leaves 5,000 sockets in TIME_WAIT on this side
# for 60 s, and the default 28,232 local ports run out after five such tests
# in a minute: redis-benchmark then skips its GET test, printing no
# error. Use more ports, and let connect() reuse TIME_WAIT ones safely.
printf "%s\n" "net.ipv4.ip_local_port_range = 1024 65535" \
  "net.ipv4.tcp_tw_reuse = 1" | sudo tee /etc/sysctl.d/90-bench.conf
sudo sysctl -q -p /etc/sysctl.d/90-bench.conf
redis-benchmark --version
memtier_benchmark --version | head -1
