# Sourced by the chapter's scripts. measure CMD...: run CMD with cyclictest
trap "sudo pkill -x cyclictest" EXIT
# on CPU 0 for exactly as long, then print the worst scheduling pause.
measure() {
  sudo cyclictest -m -p 99 -t 1 -a 0 -i 1000 -q -D 600 > /tmp/ch06-ct 2>&1 &
  sleep 0.3
  "$@"
  sudo pkill -INT -x cyclictest; wait
  awk '/Max:/ {print "  cyclictest max pause:", $NF, "us"}' /tmp/ch06-ct
}
