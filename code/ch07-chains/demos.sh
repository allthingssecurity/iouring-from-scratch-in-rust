#!/bin/sh
# Chapter 7's three small demos: chains, deadlines, cancels.
cd "$(dirname "$0")"
./build.sh >/dev/null || exit 1
T=../target/release
$T/chains && $T/deadlines && $T/cancels
