#!/bin/sh
# Baseline for PostgreSQL 18 (io_method=io_uring, otherwise the packaged
# configuration): pgbench's default TPC-B-like script at scale 10, 4 clients,
# 2 threads, 30 s, three runs, with the VM's worst pause next to each.
cd "$(dirname "$0")"
. ./pause.sh
RUNS=${1:-3}
PG="sudo -u postgres"
sudo systemctl start postgresql@18-main
$PG psql -qAt -c "ALTER SYSTEM SET io_method = io_uring"
sudo systemctl restart postgresql@18-main
$PG dropdb --if-exists bench; $PG createdb bench
$PG pgbench -i -q -s 10 bench 2>&1 | tail -1
# Writes the boot disk completed (field 8 of /proc/diskstats), to compare
# with pd-standard's cap of 45 writes per second on 30 GB.
DEV=$(basename "$(findmnt -no SOURCE /)")
writes() { awk -v d="$DEV" "\$3 == d {print \$8}" /proc/diskstats; }
for i in $(seq 1 $RUNS); do
  pause_start; w0=$(writes)
  r=$($PG pgbench -c 4 -j 2 -T 30 bench 2>/dev/null |
      grep -E "^(latency average|tps)" | sed -E "s/ \(without.*//" |
      tr "\n" " ")
  w1=$(writes)
  echo "pgbench run $i: $r disk writes/s $(( (w1 - w0) / 30 ))" \
    "pause $(pause_stop)"
done
sudo systemctl stop postgresql@18-main
