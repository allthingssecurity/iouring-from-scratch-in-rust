# War stories, chapter 16

## 1. Every buffered io_uring write went to a worker thread

What happened: `smallio write` (64-byte pwrite-style writes at increasing offsets, no fsync) took about 6.0 µs per
write through io_uring at queue depth 1, against 1.4 µs for `pwrite`, on ext4; 5.6 µs against 1.3 µs on tmpfs. The
program's own count of `iou-wrk` threads in /proc/self/task said 1 after every io_uring write run, 0 after reads.

Cause (proved with tracepoints, `punt.sh`): during 20,000 writes at depth 1 and 20,000 at depth 32,
`io_uring:io_uring_queue_async_work` fired 40,000 times on ext4 and 40,000 times on tmpfs, i.e. for every WRITE;
for 40,000 cached READs it fired 0 times. On kernel 7.0.0-1018-gcp neither ext4 nor tmpfs lets io_uring issue a
buffered write without the risk of blocking, so every write is handed to io-wq, and writes to one inode are
serialised (one worker). Batched 32 per enter the cost is paid once per batch and io_uring beats `pwrite` (1.2 µs
ext4, 1.0 µs tmpfs).

## 2. bpftrace -c leaves root-owned files behind

`punt.sh` runs `sudo bpftrace -c "smallio write FILE ..."`; the traced command runs as root, so the output files in
/var/tmp and /dev/shm became root's, and the cleanup `rm -f` (as the normal user, in sticky /tmp-like directories)
failed with "Operation not permitted". The next `smallio.sh` would have failed to open them for writing. Fix:
`sudo rm -f` in punt.sh.

## 3. A run five times slower, flagged only by the pause column

What happened: in the first `kvlat.sh` pass, kvring-threads with one connection gave 22,712 requests/s in run 1 and
then 3,836 to 4,919 in runs 2 to 5, p50 117 to 222 µs (results/raw/ch16-kvlat.txt). cyclictest's worst pause on
CPU 0 was 800 to 1,092 µs in those runs, against 120 to 330 µs in normal runs. The same five runs 15 minutes later
(ch16-kvlat2.txt) gave 23,013 to 23,246 requests/s with pauses of 146 to 332 µs.

Not fully explained. Around the same time PostgreSQL's warm-cache pgbench -S runs also dropped sharply in a few runs
(9,505 and 11,159 tps instead of about 14,400 in ch16-pgwarm2.txt; 3,894 and 192 tps in a diagnostic run), and
/proc/pressure/io showed about 11% of time stalled on I/O over the minute, i.e. the "warm" database was being read
from the 30 GB pd-standard disk. /proc/vmstat showed about 1.2 million file pages reclaimed by kswapd since boot,
though the VM had 5 GB free when checked. No drop_caches in dmesg, no other lab process running. We kept every
file, used only runs with normal pauses, and added a per-run "stalled on I/O" figure (PSI) to pgwarm.sh, plus an
explicit read of every file of the cluster before each io_method, so that a cold run can't pass as a warm one.

## 4. pgbench -S does not use io_uring at all

What we expected: `io_method` to matter for a select-only pgbench whose data is in the page cache but not in
shared_buffers. What `pgdiag.sh` measured: during a 20-second pgbench -S run with io_method=io_uring (about 290,000
transactions), io_uring saw between 5 and 32 submissions in total. PostgreSQL 18 uses asynchronous I/O for read
streams (sequential scans, bitmap heap scans, VACUUM); a B-tree index lookup reads one page and waits for it, which it
does synchronously whatever io_method says. So io_method cannot explain any difference in pgbench -S, and the
measured differences between methods are noise.

## 5. psql's \timing and printf

`pgdiag.sh` first sent "\timing on" through `printf "\\timing on..."`; sh turned `\\` into `\`, printf then read
`\t` as a tab, and PostgreSQL received "<TAB>iming on": `ERROR: syntax error at or near "iming"`. Needs
`printf "\\\\timing on..."` in a double-quoted sh string.

## 6. The "sequential scan" that read nothing

What happened: pgwarm.sh first timed `SELECT count(*) FROM pgbench_accounts` as its sequential scan, about 600 ms
with every io_method. A diagnostic with bpftrace counting the postgres processes' system calls during one count(*)
saw 209 pread64 and 3 io_uring_enter calls, far too few for a 640 MB table.

Cause: `EXPLAIN` shows a Parallel Index Only Scan using pgbench_accounts_pkey (about 107 MB, which fits in the
128 MB shared_buffers), so the query read almost nothing from the kernel. `SELECT sum(abalance)` needs the heap and
gets a Parallel Seq Scan. Under io_method=io_uring that one scan made 10,110 io_uring submissions (1,806 READ,
8,304 READV) in 9,148 io_uring_enter calls, and 5,274 of them (52%) went to io-wq workers although every page was
in the page cache (results/raw/ch16-pgdiag3.txt). Earlier count(*) numbers in ch16-pgwarm*.txt are kept but not used
for the io_method comparison.
