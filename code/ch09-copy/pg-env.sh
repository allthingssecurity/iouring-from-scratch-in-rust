# Shared by the chapter's PostgreSQL scripts: our own cluster, run as our
# user on port 5439, so it can't collide with the packaged one. It lives on
# the 100 GB pd-balanced disk mounted at /mnt/fast (see the chapter).
W=${W:-/mnt/fast/ch09}
PGBIN=/usr/lib/postgresql/18/bin
PGDATA=$W/pg
PGPORT=5439
PGHOST=/tmp
PGUSER=postgres
export PGDATA PGPORT PGHOST PGUSER
# the disk under $W, for iostat and bpftrace (sdb on our VM)
_p=$(readlink -f /sys/dev/block/$(findmnt -no MAJ:MIN -T "$W" | tr -d " "))
[ -f "$_p/partition" ] && _p=$(dirname "$_p")
PGDEV=$(basename "$_p")

. ./nolock.sh
. ./cyc.sh
PSQL="$PGBIN/psql -X -q -d postgres"
pg_start() { # if it isn't running yet
  $PGBIN/pg_ctl status >/dev/null ||
    $PGBIN/pg_ctl -w -l "$W/pg.log" start >/dev/null
}
pg_stop() { # leave the shared VM quiet for the next person
  $PGBIN/pg_ctl -w stop -m fast >/dev/null
}
pg_restart() {
  $PGBIN/pg_ctl -w -l "$W/pg.log" restart -m fast >/dev/null
}
cold() { # empty the page cache, then PostgreSQL's own buffers
  sync
  echo 3 | sudo tee /proc/sys/vm/drop_caches >/dev/null
  pg_restart
}
