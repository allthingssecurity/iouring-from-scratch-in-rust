#!/bin/sh
# How long does a blocking connect to an address that never answers take?
# (192.0.2.1 is TEST-NET-1, RFC 5737.) No lock needed: it only waits.
cat /proc/sys/net/ipv4/tcp_syn_retries
S=$(date +%s.%N)
timeout 300 bash -c "exec 3<>/dev/tcp/192.0.2.1/80"
E=$(date +%s.%N)
echo "blocking connect to 192.0.2.1:80 gave up after $(echo "$E - $S" | bc) s"
