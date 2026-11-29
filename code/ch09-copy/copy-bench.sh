#!/bin/sh
# Copy the same file with each tool, cold: page cache emptied before every
# run. "returned" is when the tool exits; "durable" adds the sync that puts
# what it left in the page cache on the disk.
# Usage: ./copy-bench.sh SRC DSTDIR RUNS TOOL...
#   TOOL is cp, rsync, fio, or "ucp OPTIONS" (one quoted word)
cd "$(dirname "$0")"; . ./cyc.sh
UCP=$(realpath ../target/release/ucp)
SRC=$1; DIR=$2; RUNS=$3; shift 3
SIZE=$(stat -c %s "$SRC")
mkdir -p "$DIR"; DST=$DIR/copy.dat
echo "# $SRC, $((SIZE / 1048576)) MiB, to $DIR ($(df --output=fstype "$DIR" |
  tail -1))"
echo "tool                        returned durable    MB/s  user   sys pause"
for tool in "$@"; do
  for r in $(seq 1 "$RUNS"); do
    rm -f "$DST" "$DST.fio"; sync
    echo 3 | sudo tee /proc/sys/vm/drop_caches >/dev/null
    cyc_start; t0=$(date +%s.%N)
    case $tool in
      cp) /usr/bin/time -f "%U %S" -o /tmp/ch09-time cp "$SRC" "$DST" ;;
      rsync) /usr/bin/time -f "%U %S" -o /tmp/ch09-time \
               rsync --whole-file "$SRC" "$DST" ;;
      fio) # the disk doing a copy's work: read SRC and write as much
        /usr/bin/time -f "%U %S" -o /tmp/ch09-time fio --ioengine=io_uring \
          --direct=1 --bs=1M --iodepth=8 --name=r --filename="$SRC" \
          --rw=read --name=w --filename="$DST.fio" --rw=write \
          --size="$SIZE" >/dev/null ;;
      ucp*) /usr/bin/time -f "%U %S" -o /tmp/ch09-time \
              $UCP ${tool#ucp} "$SRC" "$DST" >/dev/null ;;
    esac
    t1=$(date +%s.%N); sync; t2=$(date +%s.%N); m=$(cyc_stop)
    if [ "$r" = 1 ] && [ "$tool" != fio ]; then
      cmp -s "$SRC" "$DST" || echo "COPY DIFFERS: $tool"
    fi
    awk -v t="$tool" -v a="$t0" -v b="$t1" -v c="$t2" -v s="$SIZE" \
      -v cpu="$(cat /tmp/ch09-time)" -v m="$m" 'BEGIN {split(cpu, u, " ");
      printf "%-27s %8.2f %7.2f %7.1f %5.2f %5.2f %5s\n",
        t, b - a, c - a, s / 1e6 / (c - a), u[1], u[2], m}'
  done
done
rm -f "$DST" "$DST.fio"
