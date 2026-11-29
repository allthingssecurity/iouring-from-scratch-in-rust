#!/bin/sh
# Start PostgreSQL 18 (io_method=io_uring), MariaDB and Dragonfly, find every
# process with an io_uring instance open, and print the fdinfo of one ring
# of each. Stops them again at the end.
PSQL="sudo -u postgres psql -qAt"
sudo systemctl start postgresql@18-main
$PSQL -c "ALTER SYSTEM SET io_method = io_uring"
$PSQL -c "CREATE TABLE IF NOT EXISTS fdscan AS
          SELECT g AS id, repeat('x', 200) AS pad
          FROM generate_series(1, 100000) g"
sudo systemctl restart postgresql@18-main mariadb
# Dragonfly wants 256 MiB per thread and, unless told, takes 80% of the
# memory available; next to the other two on the 1 GB e2-micro that is too
# little and it exits. --maxmemory sets the limit itself.
dragonfly --port 6381 --dir /tmp --dbfilename "" --proactor_threads 2 \
  --maxmemory=512mb --logtostderr > /tmp/df.log 2>&1 &
sleep 3
echo "== the quick look"
echo "\$ sudo ls -l /proc/*/fd | grep -c io_uring"
sudo sh -c "ls -l /proc/*/fd 2>/dev/null" | grep -c io_uring
echo "== io_uring instances per process"
sudo find /proc/[0-9]*/fd -lname "anon_inode:\[io_uring\]" 2>/dev/null |
  cut -d/ -f3 | sort -n | uniq -c | while read n pid; do
    printf "%-6s %-26s %4s rings\n" "$pid" \
      "$(tr "\0" " " < /proc/$pid/cmdline | cut -c1-26)" "$n"
  done
show() { # $1 = name, $2 = pid
  fd=$(sudo find /proc/$2/fd -lname "anon_inode:\[io_uring\]" 2>/dev/null |
       head -1 | cut -d/ -f5)
  echo "== $1: /proc/$2/fdinfo/$fd"
  sudo cat /proc/$2/fdinfo/$fd
}
PM=$(sudo head -1 /var/lib/postgresql/18/main/postmaster.pid)
show "PostgreSQL postmaster (first of its rings)" "$PM"
# Every PostgreSQL process inherits all the postmaster's rings and uses one.
# Find a backend's own ring: the one whose SqTail moves during its query.
tails() { for f in $(sudo find /proc/$PM/fd -lname "anon_inode:\[io_uring\]" |
          cut -d/ -f5); do
            echo "$f $(sudo grep SqTail /proc/$PM/fdinfo/$f | cut -f2)"
          done | sort -n; }
tails > /tmp/t0
$PSQL -c "SELECT pg_backend_pid()" -c "SET max_parallel_workers_per_gather=0" \
  -c "SELECT count(*) FROM fdscan" > /tmp/be
tails > /tmp/t1
echo "backend $(head -1 /tmp/be): rings whose SqTail moved (fd old new):"
join /tmp/t0 /tmp/t1 | awk "\$2 != \$3"
FD=$(join /tmp/t0 /tmp/t1 | awk "\$2 != \$3 {print \$1; exit}")
[ -n "$FD" ] && { echo "== that ring, /proc/$PM/fdinfo/$FD";
  sudo grep -E "^(Sq|Cq|SQEs|CQEs|User)" /proc/$PM/fdinfo/$FD; }
show "MariaDB" "$(pidof mariadbd)"
echo "MariaDB says: $(sudo journalctl -u mariadb -b --no-pager |
  grep -o "InnoDB: Using [a-z_]*" | tail -1)"
DF=$(pidof dragonfly)
show "Dragonfly" "$DF"
echo "Dragonfly threads: $(ls /proc/$DF/task | wc -l)"
grep -m1 -o "Running [0-9]* io threads" /tmp/df.log
grep -m1 -io "io_uring[^\"]*" /tmp/df.log | cut -c1-70
kill "$DF"
sudo systemctl stop postgresql@18-main mariadb
