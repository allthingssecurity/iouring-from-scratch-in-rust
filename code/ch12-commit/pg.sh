#!/bin/sh
# PostgreSQL 18's own group commit. A cluster of our own on DIR (port 5440),
# a 100,000-row table, and pgbench running set.sql: one UPDATE of a random
# row per transaction, so one commit per statement, like one SET.
# Usage: pg.sh DIR DELAY_US [CONFIG...]
#   CONFIG: on (synchronous_commit=on, commit_delay=0, the default)
#           delay (commit_delay=DELAY_US, commit_siblings=5)
#           off (synchronous_commit=off: no waiting for the WAL flush)
cd "$(dirname "$0")"
DIR=${1:?usage: pg.sh DIR DELAY_US [CONFIG...]}; DELAY=${2:?delay}; shift 2
[ $# -gt 0 ] || set -- on delay off
B=/usr/lib/postgresql/18/bin; PGDATA=$DIR/ch12-pg; L=$DIR/ch12-pglog
export PGHOST=/tmp PGPORT=5440 PGDATABASE=postgres
rm -rf $PGDATA $L; mkdir -p $L
$B/initdb -D $PGDATA --no-sync >/dev/null || exit 1
pg() { # synchronous_commit commit_delay
  $B/pg_ctl -D $PGDATA -l $L/server.log -w -o "-p 5440 -k /tmp \
    -c shared_buffers=256MB -c max_connections=200 \
    -c synchronous_commit=$1 -c commit_delay=$2 -c commit_siblings=5" \
    start >/dev/null
}
pg on 0
psql -q -c "CREATE TABLE kv (k int PRIMARY KEY, v text)" \
  -c "INSERT INTO kv SELECT g, 'x' FROM generate_series(1, 100000) g" \
  -c "VACUUM ANALYZE kv" -c "CHECKPOINT"
$B/pg_ctl -D $PGDATA -w stop >/dev/null
psql_val() { psql -At -c "$1"; }
for cfg in "$@"; do
  case $cfg in
    on) pg on 0 ;; delay) pg on $DELAY ;; off) pg off 0 ;;
  esac
  echo "== $cfg: $(psql_val "SELECT string_agg(name || '=' || setting, \
    ' ' ORDER BY name) FROM pg_settings WHERE name IN ('synchronous_commit',\
    'commit_delay', 'commit_siblings', 'wal_sync_method')")"
  for c in 1 8 32 128; do
    for run in 1 2 3; do
      rm -f $L/pgb*
      psql -q -c "CHECKPOINT" -c "SELECT pg_stat_reset_shared('io')" >/dev/null
      out=$(../ch07-chains/pauses.sh pgbench -n -f set.sql -c $c -j 2 \
        -T 10 -l --log-prefix=$L/pgb 2>&1)
      tx=$(echo "$out" | awk '/actually processed/ {print $NF}')
      tps=$(echo "$out" | awk '/^tps/ {printf "%.0f", $3}')
      pause=$(echo "$out" | awk '/pause/ {print $(NF-1)}')
      syncs=$(psql_val "SELECT sum(fsyncs) FROM pg_stat_io \
        WHERE object = 'wal'")
      # pgbench's log: the third field is each transaction's latency in us.
      cat $L/pgb* | awk '{print $3}' | sort -n | awk -v n=$tx '
        { a[NR] = $1 } END { printf "%.2f %.2f %.2f", a[int(n * 0.5)] / 1000,
          a[int(n * 0.99)] / 1000, a[NR] / 1000 }' > $L/pct
      read p50 p99 max < $L/pct
      echo "$cfg c=$c run $run: $tps tx/s, p50 $p50 ms, p99 $p99 ms," \
        "max $max ms, $tx tx / $syncs WAL syncs, pause $pause us"
    done
  done
  $B/pg_ctl -D $PGDATA -w stop >/dev/null
done
rm -rf $PGDATA $L
