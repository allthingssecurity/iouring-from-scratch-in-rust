#!/bin/sh
# Does the disk keep its speed over minutes, or burst and then slow down?
# Each test runs SECS seconds (O_DIRECT, io_uring engine) and prints the
# rate of every 10-second interval.
# Usage: ./disk-long.sh DIR [SECS] [TEST...]
#   TEST: seqread seqwrite randread1 randread32 randwrite32
cd "$(dirname "$0")"; . ./cyc.sh
DIR=${1:?usage: disk-long.sh DIR [SECS] [TEST...]}; SECS=${2:-120}
shift; [ $# -gt 0 ] && shift
[ $# -gt 0 ] || set -- seqread randread1 randread32 randwrite32 seqwrite
F=$DIR/fio.dat; L=/tmp/ch09-fiolog
mkdir -p "$DIR"
[ -f "$F" ] || fio --name=fill --filename="$F" --size=2G --rw=write \
  --bs=1M --direct=1 --ioengine=libaio --iodepth=8 >/dev/null
echo "# $DIR, $SECS s per test, values per 10 s interval"
for t in "$@"; do
  case $t in
    seqread) a="--rw=read --bs=1M --iodepth=8"; u=MB/s ;;
    seqwrite) a="--rw=write --bs=1M --iodepth=8"; u=MB/s ;;
    randread1) a="--rw=randread --bs=4k --iodepth=1"; u=IOPS ;;
    randread32) a="--rw=randread --bs=4k --iodepth=32"; u=IOPS ;;
    randwrite32) a="--rw=randwrite --bs=4k --iodepth=32"; u=IOPS ;;
  esac
  rm -f $L*
  cyc_start
  fio --name="$t" --filename="$F" --size=2G --ioengine=io_uring --direct=1 \
    $a --time_based --runtime="$SECS" --log_avg_msec=10000 \
    --write_bw_log=$L --write_iops_log=$L > /dev/null
  m=$(cyc_stop)
  # fio's logs: msec, value (KiB/s or IOPS), direction, ...
  if [ $u = MB/s ]; then f=$L"_bw.1.log"; k=1.024; else f=$L"_iops.1.log"; k=1; fi
  printf "%-12s %-5s" "$t" "$u"
  awk -F, -v k=$k '{printf " %.0f", $2 * k / (k == 1 ? 1 : 1000)}' "$f"
  echo "  (max pause $m us)"
done
