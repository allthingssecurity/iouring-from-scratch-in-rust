#!/bin/sh
# What PostgreSQL 18 (io_method=io_uring) and MariaDB 10.11 do when the
# kernel refuses io_uring: kernel.io_uring_disabled set to 1 and to 2, then
# back to 0. Puts the sysctl back to 0 and stops both servers at the end.
cd "$(dirname "$0")"
echo "# $(hostname -s), $(nproc) vCPUs, kernel $(uname -r), $(date -u +%F)"
B=/usr/lib/postgresql/18/bin
D=/var/tmp/ch15-pg
PG="sudo -u postgres"
LOG=/tmp/ch15-pg.log
cleanup() {
  $PG $B/pg_ctl -D $D -m fast stop >/dev/null 2>&1
  sudo systemctl stop mariadb
  sudo sysctl -q kernel.io_uring_disabled=0
}
trap cleanup EXIT
trap "exit 1" INT TERM
sudo systemctl stop postgresql mariadb
if ! sudo test -f $D/PG_VERSION; then
  sudo install -d -o postgres -m 700 $D
  $PG $B/initdb -D $D >/dev/null
fi
pg() { # $1 = sysctl value
  sudo sysctl -q kernel.io_uring_disabled=$1
  echo "== PostgreSQL 18, io_method=io_uring, kernel.io_uring_disabled=$1"
  sudo rm -f $LOG; sudo -u postgres touch $LOG
  $PG $B/pg_ctl -D $D -o "-p 5440 -k /tmp -c io_method=io_uring" -l $LOG \
    -w -t 10 start >/dev/null 2>&1
  echo "pg_ctl start: exit $?"
  sed -E "s/^[0-9-]+ [0-9:.]+ UTC \[[0-9]+\] //" $LOG | cut -c1-150
  if $PG $B/pg_ctl -D $D status >/dev/null; then
    $PG $B/psql -h /tmp -p 5440 -X -t -A -c "SHOW io_method" postgres
    pm=$(sudo head -1 $D/postmaster.pid)
    echo "io_uring rings in the postmaster:" \
      "$(sudo ls -l /proc/$pm/fd | grep -c io_uring)"
    $PG $B/pg_ctl -D $D -m fast -w stop >/dev/null
  fi
}
pg 1; pg 2; pg 0
maria() { # $1 = sysctl value
  sudo sysctl -q kernel.io_uring_disabled=$1
  echo "== MariaDB, kernel.io_uring_disabled=$1"
  since=$(date "+%Y-%m-%d %H:%M:%S")
  sudo systemctl start mariadb
  sudo journalctl -u mariadb --since "$since" -o cat | grep -i -E "uring|aio" |
    cut -c1-170
  sudo mariadb -N -e "SHOW GLOBAL VARIABLES WHERE Variable_name IN
    ('innodb_use_native_aio','innodb_linux_aio','version')"
  echo "io_uring rings in mariadbd:" \
    "$(sudo ls -l /proc/$(pidof mariadbd)/fd | grep -c io_uring)"
  sudo systemctl stop mariadb
}
ldd /usr/sbin/mariadbd | grep -E -o "lib(uring|aio)[^ ]*" | sort -u | tr "\n" " "
echo
maria 2; maria 0
