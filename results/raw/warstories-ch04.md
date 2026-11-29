# War stories, chapter 4

## The O_NONBLOCK pipe that never said EAGAIN

What happened: the first `shortread` read an empty pipe opened with `O_NONBLOCK` through io_uring, expecting
`res = -EAGAIN`, and waited with `min_complete = 1`. It hung while holding the VM lock. `/proc/PID/stack`:

    [<0>] io_cqring_wait+0x7c7/0x860
    [<0>] __do_sys_io_uring_enter+0x23d/0x3b0

Cause (proven from source and a rerun): 7.0 `io_uring/rw.c` L866-874 sets REQ_F_NOWAIT for O_NONBLOCK files only if
they do not support async retry: "If the file is marked O_NONBLOCK, still allow retry for it if it supports async.
Otherwise it's impossible to use O_NONBLOCK files reliably." Pipes do, so io_uring arms a poll and waits. The fixed
test shows `CQEs ready: 0` after 200 ms and `res 4` once a writer sends 4 bytes; `RWF_NOWAIT` on the same kind of pipe
gives `-11`.

## The page cache would not let go

What happened: `posix_fadvise(POSIX_FADV_DONTNEED)` on a freshly written /tmp file, then an `RWF_NOWAIT` read,
returned the full 1048576 bytes instead of `-EAGAIN`. Cause: the file's pages were dirty (just written by `head`),
and DONTNEED only drops clean pages. Adding `fsync(fd)` first fixed it; `mincore` now confirms `0 KiB cached`.

## An -EAGAIN that still did the I/O

What happened: after the `-EAGAIN`, the test cached "the first 64 KiB" with `pread` and expected a 65536-byte short
read from a second `RWF_NOWAIT` read. It got 524288, and `mincore` showed 512 KiB cached after the 64 KiB `pread`.
Cause (proven): printing the cached amount 500 ms after the `-EAGAIN` read, before any `pread`, already shows
`512 KiB cached`, equal to `/sys/block/sda/queue/read_ahead_kb` (512). The failed `RWF_NOWAIT` read started readahead
before returning -EAGAIN. The `pread` step was removed.

## No -EBUSY on overflow

What happened: `io_uring_enter(2)` (liburing 2.5's man page on the VM) says enter returns -EBUSY when overflowed CQEs
cannot be flushed. On 7.0 a submit with a full CQ returned 4 and `enter(0, 0, GETEVENTS)` returned 0.
Cause: v6.1 `io_cqring_wait()` had `if (!io_cqring_overflow_flush(ctx)) { ret = -EBUSY;`; the raw sources of v6.2,
v6.3, v6.6 and v7.0 have no overflow -EBUSY. (Commit not identified.)

## A use-after-free that would not reproduce, twice

What happened: 1) the session key, allocated with `vec![0u8; 64]` right after the request buffer was dropped, landed
80 bytes further on instead of in the freed block, and the key survived. Cause: `vec![0; n]` is `calloc`, which did
not take the block from glibc's tcache; `Vec::with_capacity(64)` (malloc) did, and the key was overwritten with
"GET /cart HTTP/1.1...". 2) The crash variant needs two freed 64-byte blocks on the tcache list; the second
(`spare`, never used) apparently did not exist: the program survived and the second malloc returned a fresh block.
Once the program printed `spare`'s address (so the allocation had to happen), the second malloc aborted with
`malloc(): unaligned tcache chunk detected` (exit status 134). Likely cause: LLVM removed the unused allocation/free
pair; not proven beyond the before/after behaviour.

## Clones lose capacity

What happened: `owncost`'s first version asserted on every recycled-buffer read: `left: 0, right: 4096`. Cause: the
pool was built with `vec![Vec::with_capacity(4096); 32]`; `vec![x; n]` clones `x`, and a cloned empty `Vec` has
capacity 0, so `ownring` (which reads into spare capacity) asked the kernel for 0 bytes. Built the pool with
`(0..32).map(|_| Vec::with_capacity(4096))` instead.

## Somebody else's database in my benchmark

What happened: run 3 of the first `owncost` benchmark gave 1,409 ns per read for rawring against 547 in runs 1 and 2
(cyclictest max 2,286 us). `ps` right after showed `mariadbd` at 25% CPU: another chapter's experiment (the VM is
shared) had left MariaDB busy outside the lock. The benchmark was rerun with five runs, and `bench.sh` now prints the
load average and the busiest process before each run.

## A benchmark that vanished halfway

What happened: one rerun of `bench.sh` printed runs 1 and 2, then nothing; the local ssh client stayed connected, but
on the VM there was no `owncost`, no `bench.sh` and no `flock` of ours, and another lab job held the lock. The
remote side of the session had gone (cause not found). The benchmark was rerun as
`nohup ./bench.sh > ~/ch04-owncost.out` inside `locked.sh`, so a dropped ssh session can no longer kill it halfway.
