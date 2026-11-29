#!/bin/sh
# Copy the whole data directory: ucp and cp with the server stopped (a cold
# copy is a consistent one), pg_basebackup from the running server, idle.
# Cold page cache every run; the time includes the final sync.
# Usage: ./basebackup.sh RUNS [COPIER...]
cd "$(dirname "$0")"; . ./pg-env.sh
RUNS=$1; shift
[ $# -gt 0 ] || set -- "cp" "ucp -q 8" "ucp -q 8 --direct --fixed" \
  "pg_basebackup"
UCP=$(realpath ../target/release/ucp)
B=$W/backup
pg_stop 2>/dev/null
echo "# data directory $(du -sh "$PGDATA" | cut -f1) on $PGDEV"
echo "copier                       seconds   MB/s copied pause"
for c in "$@"; do
  for r in $(seq 1 "$RUNS"); do
    rm -rf "$B"; sync
    case $c in pg_basebackup*) pg_start ;; *) pg_stop 2>/dev/null ;; esac
    echo 3 | sudo tee /proc/sys/vm/drop_caches >/dev/null
    cyc_start; t0=$(date +%s.%N)
    case $c in
      cp) cp -a "$PGDATA" "$B" ;;
      ucp*) $UCP ${c#ucp} "$PGDATA" "$B" > /dev/null ;;
      pg_basebackup*) $PGBIN/pg_basebackup -D "$B" -X stream -c fast \
                        ${c#pg_basebackup} ;;
    esac
    sync; t1=$(date +%s.%N); m=$(cyc_stop)
    n=$(du -sb "$B" | cut -f1)
    awk -v c="$c" -v a="$t0" -v b="$t1" -v n="$n" -v m="$m" 'BEGIN {
      printf "%-27s %8.1f %6.1f %5.2f GB %5s\n", c, b - a,
        n / 1e6 / (b - a), n / 1e9, m}'
  done
done
rm -rf "$B"
pg_stop 2>/dev/null
