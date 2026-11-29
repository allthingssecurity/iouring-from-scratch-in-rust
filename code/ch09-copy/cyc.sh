# Record the VM's worst scheduling pause next to every measurement, so a
# hypervisor hiccup can't pass as a result. cyc_start; ...; cyc_stop
cyc_start() {
  sudo cyclictest -m -p 99 -t 1 -a 0 -i 1000 -q -D 3599 \
    > /tmp/ch09-cyc.txt 2>&1 &
  CYC=$!
}
cyc_stop() { # prints the worst pause in microseconds
  # Signal cyclictest itself: sudo does not pass on a signal that comes
  # from the process group of the command it runs, which is ours.
  # (-D 3599 marks our cyclictest; other writers use other durations.)
  sudo pkill -INT -f "cyclictest .* -D 3599"; wait $CYC 2>/dev/null
  for i in 1 2 3 4 5 6 7 8 9 10; do # its summary can come a bit later
    grep -q 'Max:' /tmp/ch09-cyc.txt && break; sleep 0.2
  done
  grep -o 'Max: *[0-9]*' /tmp/ch09-cyc.txt | grep -o '[0-9]*$'
}
