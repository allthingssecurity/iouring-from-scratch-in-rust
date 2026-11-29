#!/bin/sh
# Chapter 15: every experiment in order. Each script restores what it changes
# (sysctls, audit rules, AppArmor profile, the Docker daemon).
cd "$(dirname "$0")"
./build.sh >/dev/null || exit 1
for s in sysctl container db monitor audit apparmor fence; do
  echo "######## $s-demo.sh"
  ./$s-demo.sh < /dev/null
done
# Audit's per-process work and Docker's netfilter rules last until a reboot
# and make later benchmarks slower (chapter 15, section 15.7).
echo "Reboot the VM (sudo reboot) before you measure anything else."
