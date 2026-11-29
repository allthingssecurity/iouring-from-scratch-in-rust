#!/bin/sh
# Chapter 5's real systems: PostgreSQL 18 (warm and cold page cache) and
# MariaDB 10.11 (O_DIRECT and buffered), each traced for 20 s.
cd "$(dirname "$0")"
for m in warm cold; do echo "## PostgreSQL, $m page cache"; ./pg.sh $m; done
for f in O_DIRECT fsync; do
  echo "## MariaDB, innodb_flush_method=$f"; ./maria.sh $f
done
