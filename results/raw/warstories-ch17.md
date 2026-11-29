# War stories, chapter 17

## 1. A log per thread replays SETs in the wrong order (design, found before coding)

The first plan for kvring-final was chapter 11's kvring-rt (any thread locks any shard) plus a log per thread. Two
SETs of the same key from clients on two threads would then be recorded in two files, with no order between them;
replay of `log.0` then `log.1` can restore the older value, and INCR replays against the wrong base. Options weighed:
one shared log (chapter 12's kvring-group: correct, but one lock and one sync for all threads), sequence numbers per
shard merged at replay (a gap problem: a durable record after a non-durable one on another thread), or owner threads.
kvring-final uses owners: each key is run, logged and synced only by the thread its hash picks; other threads send it
the command (`mailbox.rs`). This is why shared-nothing systems (Seastar, Dragonfly) route commands instead of locking.

## 2. redis-benchmark started before the listener hangs for ever

`smoke.sh` with `-t 2` hung for minutes. Both server threads were in `io_cqring_wait`, redis-benchmark was running, and
`AOFSTATS` said `commits 0 records 0`: the server had never received a SET. Cause: each thread first writes and syncs
its 64 MiB preallocated log, which takes longer than the script's `sleep 0.5`, so redis-benchmark started while
nothing listened ("Could not connect to Redis at 127.0.0.1:6405: Connection refused", "WARNING: Could not fetch server
CONFIG") and then never sent anything. Reproduced twice with `--prealloc 64` and a 0.3 s sleep; with the server ready
first, `-c 8`, `-c 16`, `-c 32` all completed. Fix: every script waits for `PING` to answer before starting a client.

## 3. Redis is the cheapest server per request in chapter 10, the most expensive here

Chapter 10 (two kvring threads, Redis single-threaded, client on a second VM, about 64,000 to 72,700 requests a second
at 50 connections): Redis 14.7 to 14.8 µs of CPU per request, kvring-uring 16.4 to 16.7. This chapter (one server
thread pinned to CPU 1, redis-benchmark on CPU 0 over loopback, 35,600 to 43,000 requests a second): Redis 20.66 to
20.80 µs, kvring-uring 13.74 to 14.31 (`ch17-perf.txt`, three runs each, cyclictest worst 221 µs and under for Redis
runs 1 and 3). The profile says Redis spent about twice kvring's user-space time (4.4 against 2.2 µs) and more in system
call crossings and scheduling. Not resolved: I did not rerun chapter 10's two-VM setup (the client VM no longer
exists and this brief forbids creating VMs). Both numbers are quoted with their setups.

## 4. CPU 1 busy time disagrees with the process's own CPU time in one run

`redis run 2`: process CPU 20.66 µs per request (like runs 1 and 3), but CPU 1's busy time from `/proc/stat` only
7.78 µs per request, in a run whose cyclictest worst pause was 5,396 µs. If Redis had been scheduled away from CPU 1 it
would contradict `taskset -c 1`; steal time is not in our busy sum, so a long hypervisor pause during the run is the
likely explanation, unproven. The run is left out of the per-bucket totals and the exclusion is stated in the chapter.

## 5. All three Redis runs of getlat.sh saw 5.9 to 8.2 ms pauses

With 32 clients sending durable SETs to Redis (`appendfsync always`) and one client sending GETs, cyclictest on CPU 0
saw worst pauses of 5,899, 8,248 and 6,000 µs; every other server in the same session stayed under 225 µs. Not
investigated. The pauses could explain Redis's GET maxima (28 to 31 ms in two runs), not its p50 of 2.77 to 2.94 ms,
which is about one commit.

## 6. kvring-final with `--sync none` looked expensive in the first CPU breakdown

The first, one-run test of `perfcpu.sh` included kvring-final with `--sync none` and showed 21 µs per request, 22% of
it in the scheduler bucket. With `--sync none` every commit is still a buffered WRITE, which ext4 sends to io-wq, and
the server was started under `taskset -c 1`, so (most likely) its io-wq worker ran on CPU 1 too. The comparison was
unfair to it and was dropped from the final runs; kvring-final's cost is measured in `commit.sh` instead, unpinned.
