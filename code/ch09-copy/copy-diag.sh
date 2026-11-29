#!/bin/sh
# Why is a buffered ucp with 8 chunks in flight slower to make its copy
# durable than one with 1? Count the write requests the disk gets, and
# their sizes, for each tool, and where io_uring ran the writes.
# Usage: ./copy-diag.sh SRC DSTDIR TOOL...   (TOOL: cp or "ucp OPTIONS")
cd "$(dirname "$0")"
UCP=$(realpath ../target/release/ucp)
SRC=$1; DIR=$2; shift 2
DST=$DIR/copy.dat; mkdir -p "$DIR"
MM=$(cat /sys/block/sdb/dev); DEVT=$(( (${MM%:*} << 20) | ${MM#*:} ))
for tool in "$@"; do
  rm -f "$DST"; sync; echo 3 | sudo tee /proc/sys/vm/drop_caches >/dev/null
  case $tool in
    cp) c="cp $SRC $DST" ;;
    ucp*) c="$UCP ${tool#ucp} $SRC $DST" ;;
  esac
  printf '#!/bin/sh\ndate +%%s.%%N > /tmp/ch09-t\n%s > /dev/null\nsync\ndate +%%s.%%N >> /tmp/ch09-t\n' \
    "$c" > /tmp/ch09-run.sh
  chmod +x /tmp/ch09-run.sh
  echo "== $tool"
  sudo bpftrace -q -e '
    tracepoint:block:block_rq_issue /args.dev == '$DEVT' &&
      strncmp(args.rwbs, "W", 1) == 0/ {
      @write_kib = hist(args.bytes / 1024); @writes = count(); }
    tracepoint:block:block_rq_issue /args.dev == '$DEVT' &&
      strncmp(args.rwbs, "R", 1) == 0/ {
      @read_kib = hist(args.bytes / 1024); @reads = count();
      @read_by[comm] = count(); }
    tracepoint:io_uring:io_uring_queue_async_work { @to_io_wq[str(args.op_str)] = count(); }
    tracepoint:io_uring:io_uring_submit_req { @sqes[str(args.op_str)] = count(); }' \
    -c "/bin/sh /tmp/ch09-run.sh" | grep -v '^$'
  awk 'NR == 1 {a = $1} NR == 2 {printf "copy plus sync: %.2f s\n", $1 - a}' \
    /tmp/ch09-t
done
rm -f "$DST" /tmp/ch09-run.sh
