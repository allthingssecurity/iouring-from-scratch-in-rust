# War stories, chapter 13

## 1. An eventfd wake-up that cost 200 microseconds

What happened: shardhop's eventfd mode (each thread's ring READs its own eventfd; the other thread WRITEs
to it through its ring) took about 214,000 ns per round trip, against about 24,000 ns for MSG_RING and
FUTEX_WAKE/WAIT (first runs, 30,000 round trips; final numbers in ch13-hop.txt).

Proof: hopwhere.sh counted the tracepoints for the run: every WRITE to an eventfd was queued to io-wq
(`@to_io_wq[WRITE]: 40001` for 20,000 round trips) and every READ was poll-armed (ch13-hopwhere.txt).

Cause, from the v7.0 source: eventfd's file_operations have `.read_iter = eventfd_read` but
`.write = eventfd_write`, no write_iter (fs/eventfd.c lines 302-311). io_uring writes such files through
`loop_rw_iter()`, which refuses a non-blocking attempt unless the file has O_NONBLOCK ("we can't support
non-blocking either. For the latter, this just causes the kiocb to be handled from an async context",
io_uring/rw.c lines 684-704). So each WRITE went to an io-wq worker, which then had to be woken, run,
and post the completion.

Fix: create the eventfd with EFD_NONBLOCK. The write then completes inline; the round trip fell to about
the MSG_RING figure. shardhop keeps the old behaviour as mode `eventfd-blocking`.

## 2. EFD-blocking writes plus DEFER_TASKRUN: a hang

What happened: `shardhop eventfd-blocking 30000 defer` never finished. ps showed the main thread in
futex_do_wait (joining the shard thread) and the shard thread in io_cqring_wait.

Cause: the client's last message (the stop message) is a WRITE that it submits with submit() and then
joins the shard without waiting on its own ring. With IORING_SETUP_DEFER_TASKRUN, deferred task work for
a ring runs only when its owner enters the kernel to wait for completions; the WRITE, which cannot run
inline on a blocking eventfd, was parked waiting for that. The trace of a 3-round-trip run is in
ch13-hopwhere.txt (defer-hang.sh). In the normal loop the client always waits right after sending, which
is why every message but the last one got through, slowly.

Lesson: on a DEFER_TASKRUN ring, a submission is not guaranteed to make progress until the submitter waits.

## 3. MSG_RING to a disabled ring: EBADFD

With DEFER_TASKRUN the rings are created with IORING_SETUP_R_DISABLED (each thread enables its own, so
it becomes the single issuer). The client sent its first MSG_RING before the shard had enabled its ring:

    thread 'main' panicked at src/main.rs:98:13:
    CQE result -77

-77 is EBADFD; io_uring/msg_ring.c (v7.0) returns it when the target has IORING_SETUP_R_DISABLED
(lines 127-128). A Barrier after both enables fixed it.

## 4. liburing's man page dates WAITID to 6.5

io_uring_enter(2) in liburing says IORING_OP_WAITID is "Available since 6.5". The uapi header first
names it at tag v6.7, and the commit (f31ecf671ddc) is in v6.7 and not v6.6 (research/notes-ch13.md).
The book uses 6.7.

## 5. libc names

`libc::FUTEX_WAKE_PRIVATE` and `FUTEX_WAIT_PRIVATE` do not exist in libc 0.2.191 (E0425); the private
variants are spelled `FUTEX_WAKE | FUTEX_PRIVATE_FLAG`.

## 6. kvsuper exited before it answered "stop"

What happened: in super-demo.sh, `echo stop | socat - TCP:127.0.0.1:7100` printed nothing, 4 runs out of 4
(ch13-super-before-fix.txt), although kvsuper stopped the workers and exited cleanly. A run with only
`status` then `stop` (no worker killed and restarted, no redis-cli) did print "stopping", and an
`strace -f` of it shows the reply submitted: `io_uring_enter(4, 3, 1, ...) = 3` after the two kill() calls.
No SEND error was reported (an error branch for the REPLY CQE was added to check).

Cause (the explanation the fix supports; I did not trace the task work itself): kvsuper handled the
RECV CQE inside its CQE loop: it called kill(SIGTERM) on both workers and
queued SEND + CLOSE in the SQ, to be submitted by the next io_uring_enter. The workers died at once on the
other CPU. Their WAITID completions are posted by task work queued to kvsuper's thread, and task work runs
on the way back to user space from any system call, here from kill() itself. So the same pass of the CQE
loop found both WAITID CQEs, marked both workers gone, and the "stopping and all gone" check returned from
main with the SEND still sitting unsubmitted in the SQ. Whether the CQEs arrived in time depended on how
fast the workers died, which is why some runs answered.

Fix: a `replying` flag, set when the SEND is queued and cleared by the CLOSE completion; kvsuper exits
only when all workers are gone and no reply is pending. With this and the fix in story 8, 6 runs out of 6
answered (stop-check.sh 6 in ch13-super.txt).

Lesson: CQEs can appear while you are still handling the previous batch, because any system call you make
in between can run task work that posts them. Don't decide "everything is done" without also accounting
for what you queued and haven't submitted.

## 7. A stray supervisor held the lab lock for 20 minutes

A debugging run started kvsuper in the background inside `locked.sh` (`flock ~/.vm.lock sh -c '...'`).
The ssh session died (gcloud: "[/usr/bin/ssh] exited with return code [255]"), but kvsuper and its two
workers kept running, and they had inherited flock's open file on ~/.vm.lock. Another locked job
waited on the lock for about 20 minutes until `kill` of those three processes released it. Lesson for the
lab scripts: anything started with `&` under locked.sh holds the lock until it exits; scripts must `wait`
for, or kill, what they start, and a failed ssh needs a check for leftovers.

## 8. EADDRINUSE on every second start

stop-check.sh ran super-demo.sh six times back to back. Runs 2, 4 and 6 failed at once:

    control socket step 4/2: Address already in use (os error 98)

(ch13-stopcheck-before-close-fix.txt). Step 4/2 is the BIND in the SOCKET, SETSOCKOPT(SO_REUSEADDR), BIND,
LISTEN chain. SO_REUSEADDR covers connections in TIME_WAIT, not a second listener. The listening socket
lives only in slot 0 of the ring's registered file table, and that table is emptied when the ring is torn
down, which the kernel finishes after the process has exited. A kvsuper started right after the previous
one exited found the old listener still bound; the failed run created no listener, so the next one
succeeded, hence every second run. (The teardown being asynchronous is my reading; the fix is the test.)

Fix: before exiting, kvsuper submits IORING_OP_CLOSE on the fixed slot and waits for its CQE. After it,
stop-check.sh 6 reported "6 of 6 runs answered stop" (ch13-super.txt).
