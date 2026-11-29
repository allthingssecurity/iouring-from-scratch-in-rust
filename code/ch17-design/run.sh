#!/bin/sh
# Everything chapter 17 measures, in two parts of under 15 minutes each, so
# each can hold the VM's lock on its own. Outputs go to ~/ch17-out/.
#   ./run.sh perf     CPU per request and where it goes (perfcpu.sh)
#   ./run.sh commit   durable SETs, and GETs next to them (commit.sh, getlat.sh)
cd "$(dirname "$0")"
./build.sh >/dev/null || exit 1
mkdir -p ~/ch17-out
case $1 in
perf) ./smoke.sh > ~/ch17-out/smoke.txt 2>&1
      ./perfcpu.sh 3 uring epoll rt redis > ~/ch17-out/perf.txt 2>&1 ;;
commit) ./commit.sh /mnt/fast 3 final final2 group redis \
          > ~/ch17-out/commit.txt 2>&1
        ./getlat.sh /mnt/fast 3 final final-all final2 group redis \
          > ~/ch17-out/getlat.txt 2>&1 ;;
*) echo "usage: run.sh perf|commit"; exit 1 ;;
esac
