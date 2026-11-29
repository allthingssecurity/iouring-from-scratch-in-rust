#!/bin/bash
# MariaDB 10.11 (InnoDB on io_uring) under a read/update load: which
# requests go to io-wq, and its iou-wrk threads (ps -L).
# Usage: ./maria.sh O_DIRECT|fsync   (innodb_flush_method)
cd "$(dirname "$0")"
FM=${1:-O_DIRECT}
M="sudo mariadb"
# Never leave the server (or the load) running for the next person.
trap 'sudo pkill mariadb-slap; sudo systemctl stop mariadb' EXIT
sudo tee /etc/mysql/mariadb.conf.d/99-ch05.cnf >/dev/null <<CNF
[mysqld]
innodb_buffer_pool_size = 64M
innodb_flush_method = $FM
CNF
T0=$(date "+%F %T")
sudo systemctl restart mariadb
sudo journalctl -u mariadb --since "$T0" -o cat | grep -m1 -i uring
$M -Nse "SELECT @@version, @@innodb_flush_method, @@innodb_use_native_aio"
if [ "$($M -Nse "SELECT COUNT(*) FROM ch05.t" 2>/dev/null)" != 1000000 ]; then
  $M -e "DROP DATABASE IF EXISTS ch05; CREATE DATABASE ch05"
  $M ch05 -e "CREATE TABLE t (id INT PRIMARY KEY, k INT, pad CHAR(200));
    INSERT INTO t SELECT seq, seq, REPEAT('x', 200) FROM seq_1_to_1000000"
fi
$M -Nse "SELECT CONCAT(ROUND((data_length+index_length)/1048576), ' MiB')
  FROM information_schema.tables WHERE table_name='t'"
# RAND() in a WHERE clause runs once per row (a full scan): pick the
# row first.
cat > /tmp/ch05.sql <<SQL
SET @id = FLOOR(1 + RAND() * 1000000);
UPDATE t SET k = k + 1 WHERE id = @id;
SET @id = FLOOR(1 + RAND() * 1000000);
SELECT pad FROM t WHERE id = @id;
SQL
P=$(pidof mariadbd)
sudo bpftrace -q dbops.bt 20 > /tmp/ch05-maria.bt &
sleep 3
sudo mariadb-slap --concurrency=8 --iterations=1 --number-of-queries=10000000 \
  --create-schema=ch05 --query=/tmp/ch05.sql --delimiter=";" >/dev/null 2>&1 &
best=0; rm -f /tmp/ch05-maria.ps # no stale list from an earlier run
for i in $(seq 32); do
  sleep 0.5
  n=$(ps -L -o comm= -p "$P" | grep -c '^iou-wrk')
  if [ "$n" -gt "$best" ]; then
    best=$n; ps -L -o pid,tid,comm -p "$P" | grep -E 'TID|iou-wrk' | head -4 \
      > /tmp/ch05-maria.ps
  fi
done
echo "threads of mariadbd: $(ls /proc/$P/task | wc -l); most iou-wrk: $best"
cat /tmp/ch05-maria.ps 2>/dev/null
sudo pkill mariadb-slap; wait
$M -Nse "SHOW GLOBAL STATUS WHERE Variable_name IN
  ('Questions','Innodb_data_reads','Innodb_data_writes')"
grep -v '^$' /tmp/ch05-maria.bt
sudo systemctl stop mariadb
