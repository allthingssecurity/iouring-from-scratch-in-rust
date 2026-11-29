#!/bin/sh
# Run a command and keep its output in ~/results/NAME on the VM, so a dropped
# ssh connection cannot lose a long benchmark. Usage: saved.sh NAME CMD...
mkdir -p ~/results
name=$1; shift
"$@" > ~/results/$name 2>&1
echo "exit $?" >> ~/results/$name
