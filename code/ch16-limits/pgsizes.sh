#!/bin/sh
# Sizes of pgwarm.sh's table and its primary key, against shared_buffers.
B=/usr/lib/postgresql/18/bin; D=/var/tmp/ch16-pg; PG="sudo -u postgres"
$PG $B/pg_ctl -D $D -o "-p 5441 -k /tmp" -l /tmp/ch16-pg.log -w start >/dev/null
$PG $B/psql -h /tmp -p 5441 -X -t -A postgres -c "SELECT
  pg_size_pretty(pg_relation_size('pgbench_accounts')) AS heap,
  pg_size_pretty(pg_relation_size('pgbench_accounts_pkey')) AS pkey,
  current_setting('shared_buffers') AS shared_buffers"
$PG $B/pg_ctl -D $D -w stop >/dev/null
