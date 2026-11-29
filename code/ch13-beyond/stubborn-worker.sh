#!/bin/sh
# A worker that ignores SIGTERM, to exercise kvsuper's shutdown deadline.
trap "" TERM
echo "stubborn worker for $1: ignoring SIGTERM" >&2
exec sleep 1000
