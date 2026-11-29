# Sourced by the benchmark scripts. pause_start runs cyclictest on CPU 0 in
# the background; pause_stop stops it and prints its worst wake-up delay,
# which is how long the VM (or CPU 0) was unable to run a thread.
pause_start() {
  rm -f /tmp/ct.$$
  sudo cyclictest -m -p 99 -t 1 -a 0 -i 1000 -q -D 600 > /tmp/ct.$$ &
  sleep 0.5
}
# Often called as $(pause_stop), in a subshell that cannot wait for
# cyclictest, so wait for its summary line to appear instead.
pause_stop() {
  sudo pkill -INT -x cyclictest
  for i in 1 2 3 4 5 6 7 8 9 10; do
    grep -q "Max:" /tmp/ct.$$ 2>/dev/null && break; sleep 0.5
  done
  echo "$(grep -o "Max: *[0-9]*" /tmp/ct.$$ | tr -s " ") us"
}
