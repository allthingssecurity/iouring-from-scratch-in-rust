#!/bin/sh
# Chapter 11: timers on one ring, then the dropped-future bug and its fix.
cd "$(dirname "$0")"
./build.sh >/dev/null || exit 1
for m in timers naive owned-nocancel owned; do
  echo "== rtdemo $m"; ../target/release/rtdemo $m
done
