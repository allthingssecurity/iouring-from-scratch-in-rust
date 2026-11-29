#!/bin/sh
# Chapter 14, every experiment the chapter quotes, in order. Needs chapter
# 9's PostgreSQL cluster (../ch09-copy/pg-setup.sh) and Dragonfly
# (../db/install.sh). On a shared VM run the steps one at a time.
set -e
cd "$(dirname "$0")"
./build.sh
sudo bpftrace -l 'tracepoint:io_uring:*'
./strace-sees.sh
./strace-full.sh 3
./perf-look.sh
./bt-demo.sh
./cpu-check.sh
./pg-tl.sh 4
./df-tl.sh 400000
