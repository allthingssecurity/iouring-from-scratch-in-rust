#!/bin/sh
# Chapter 16: every measurement in order (about 25 minutes on an
# e2-standard-2). Each script prints cyclictest's worst pause per run.
cd "$(dirname "$0")"
./build.sh >/dev/null || exit 1
./kvlat.sh 5 3 < /dev/null
./kvsys.sh < /dev/null
./kvlow.sh 3 50000 < /dev/null
./smallio.sh 5 < /dev/null
./punt.sh < /dev/null
./pgwarm.sh 5 < /dev/null
./pgdiag.sh 1 < /dev/null
./pgsizes.sh < /dev/null
./fallback.sh < /dev/null
