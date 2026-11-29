#!/bin/sh
# PostgreSQL's own fsync test on each disk: its "8kB write, fdatasync"
# figure is what the docs say to halve for commit_delay.
[ $# -gt 0 ] || set -- $HOME /mnt/fast
for dir in "$@"; do
  echo "== pg_test_fsync on $dir"
  /usr/lib/postgresql/18/bin/pg_test_fsync -s 5 -f $dir/ch12-pgtf.dat |
    sed -n '/Compare file sync methods using one 8kB write/,/^$/p'
  rm -f $dir/ch12-pgtf.dat
done
