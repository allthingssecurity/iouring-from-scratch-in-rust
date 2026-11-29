#!/bin/sh
# Chapter 13: build, then run every demo and measurement the chapter quotes.
cd "$(dirname "$0")"
./build.sh || exit 1
T=../target/release
$T/opprobe
$T/sockcmd
./super-demo.sh
./stop-check.sh 6
./deadline-demo.sh
./tee-demo.sh
./hopwhere.sh
./defer-hang.sh
./hop-bench.sh
