#!/bin/sh
# Two real servers under strace: a PostgreSQL 18 backend running a scan with
# io_method=io_uring (and =sync, to compare), and Redis serving
# redis-benchmark. Needs code/db/install.sh. Starts and stops both servers.
cd "$(dirname "$0")"
PSQL="sudo -u postgres psql -qAt"
# Count the syscalls of one process in strace -f output, most frequent first.
count() { awk -v p="$2" "\$1 == p" "$1" | grep -v resumed |
  sed -nE "s/^[0-9]+ +([0-9:.]+ +)?([a-z_0-9]+)\(.*/\2/p" |
  sort | uniq -c | sort -rn | head -${3:-8}; }

pg_scan() { # $1 = io_method
  sudo systemctl start postgresql@18-main
  $PSQL -c "ALTER SYSTEM SET io_method = $1"
  # Restart: io_method needs it, and it empties shared_buffers, so the scan
  # has to read the table (from the page cache) again.
  sudo systemctl restart postgresql@18-main; sleep 2
  echo "io_method = $($PSQL -c "SHOW io_method")"
  PM=$(sudo head -1 /var/lib/postgresql/18/main/postmaster.pid)
  sudo strace -f -tt -o /tmp/pg-$1.txt -p "$PM" 2>/dev/null & ST=$!
  sleep 1
  # One process does the whole scan: no parallel workers.
  $PSQL -c "SET max_parallel_workers_per_gather = 0" \
    -c "SELECT count(*), pg_size_pretty(pg_relation_size('scan')) FROM scan"
  sleep 1; sudo kill $ST; wait $ST 2>/dev/null
  # The backend is the process that ran the most syscalls.
  BE=$(awk "{print \$1}" /tmp/pg-$1.txt | sort | uniq -c | sort -rn |
       awk "NR==1 {print \$2}")
  echo "backend pid $BE, syscalls by name:"; count /tmp/pg-$1.txt "$BE"
}

sudo systemctl start postgresql@18-main
echo "== PostgreSQL $($PSQL -c "SHOW server_version")"
$PSQL -c "SELECT 1 FROM pg_tables WHERE tablename = 'scan'" | grep -q 1 ||
  $PSQL -c "CREATE TABLE scan AS SELECT g AS id, repeat('x', 200) AS pad
            FROM generate_series(1, 1000000) g" &&
  $PSQL -c "VACUUM ANALYZE scan" # set hint bits now, not during the scans
pg_scan sync
pg_scan io_uring
echo "first io_uring_enter lines of the backend:"
grep "^$BE .*io_uring_enter" /tmp/pg-io_uring.txt | head -4 | cut -c1-110
echo "its io_uring_enter calls by (fd, to_submit, min_complete, flags):"
grep "^$BE .*io_uring_enter(" /tmp/pg-io_uring.txt |
  sed -E "s/.*io_uring_enter\(([^,]+, [^,]+, [^,]+, [^,]+),.*/\1/" |
  sort | uniq -c | sort -rn
sudo systemctl stop postgresql@18-main

echo "== Redis $(redis-server --version | cut -d" " -f3 | tr -d v=)"
sudo systemctl start redis-server; sleep 1
RP=$(pidof redis-server)
sudo strace -f -tt -o /tmp/redis.txt -p "$RP" 2>/dev/null & ST=$!
sleep 1
redis-benchmark -t get -n 20000 -c 10 -q | tr "\r" "\n" | grep "per sec"
sleep 1; sudo kill $ST; wait $ST 2>/dev/null
echo "main thread $RP, syscalls by name:"; count /tmp/redis.txt "$RP" 6
echo "a few lines from the middle:"
grep "^$RP " /tmp/redis.txt | sed -n "20000,20006p" |
  sed -e "s/\"[^\"]*\"\.*/\"...\"/" | cut -c1-110
sudo systemctl stop redis-server
