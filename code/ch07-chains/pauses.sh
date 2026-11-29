#!/bin/sh
# Run a command while cyclictest wakes a real-time thread on CPU 0 every
# millisecond, then print the longest it waited past its wake-up time. A
# hypervisor pause long enough to spoil a benchmark shows up here.
# Usage: pauses.sh COMMAND [ARGS...]
log=$(mktemp)
sudo cyclictest -m -p 99 -t 1 -a 0 -i 1000 -q >"$log" 2>&1 &
ct=$!
sleep 0.5
"$@"
rc=$?
sudo kill -INT $ct 2>/dev/null
wait $ct 2>/dev/null
max=$(grep -o "Max: *[0-9]*" "$log" | awk '{print $2}')
echo "cyclictest worst pause during the run: ${max:-?} us"
rm -f "$log"
exit $rc
