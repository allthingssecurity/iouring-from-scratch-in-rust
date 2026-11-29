#!/bin/sh
# Make the chapter's PostgreSQL 18 cluster: a 4 GB table to scan (four times
# the reader's e2-micro RAM) and a pgbench database for the backup test.
# Usage: ./pg-setup.sh [rows of the big table] [pgbench scale]
set -e
cd "$(dirname "$0")"; . ./pg-env.sh
ROWS=${1:-7500000}; SCALE=${2:-50}
mkdir -p "$W"
if [ ! -d "$PGDATA" ]; then
  $PGBIN/initdb -A trust -U postgres "$PGDATA" >/dev/null
  cat >> "$PGDATA/postgresql.conf" <<EOF
port = $PGPORT
listen_addresses = ''
unix_socket_directories = '/tmp'
max_parallel_workers_per_gather = 0  # one backend does the whole scan
track_io_timing = on
EOF
fi
pg_start
$PGBIN/postgres --version
if ! $PSQL -tAc "select 1 from pg_class where relname = 'big'" | grep -q 1
then
  # About 540 bytes a row, 15 rows to an 8 KiB page.
  $PSQL -c "create table big as select g as id, repeat('x', 500) as pad
            from generate_series(1, $ROWS) g"
  $PSQL -c "vacuum analyze big"
fi
if ! $PSQL -tAc "select 1 from pg_database where datname = 'bench'" |
     grep -q 1; then
  $PSQL -c "create database bench"
  $PGBIN/pgbench -q -i -s "$SCALE" -d bench 2>&1 | tail -1
fi
$PSQL -c "select pg_size_pretty(pg_relation_size('big')) as big,
  pg_size_pretty(pg_database_size('bench')) as bench,
  (select setting from pg_settings where name = 'io_method') as io_method"
du -sh "$PGDATA"
pg_stop
