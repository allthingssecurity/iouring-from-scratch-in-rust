#!/bin/sh
# Chapter 8: build every version, check the copies, then measure.
cd "$(dirname "$0")"
./build.sh >/dev/null || exit 1
./smoke.sh | grep -v " ok$"; echo "smoke test done"
./sizes.sh
./buildtime.sh 3
./bench.sh 256 5
./iowq.sh
./perf128.sh
./dropread.sh
