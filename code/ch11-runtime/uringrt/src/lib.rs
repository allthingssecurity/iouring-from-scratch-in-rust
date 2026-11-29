//! uringrt: a small async runtime over io_uring, written for chapter 11.
//! One ring per thread, one future per operation, owned buffers, a timer,
//! spawn, and operations that stay safe when their future is dropped.
//! Not a general-purpose runtime: no cross-thread wakeups, no files.
mod driver;
mod executor;
pub mod net;
mod op;
pub mod time;

#[path = "../../../ch10-server/kvring-uring/src/bufring.rs"]
mod bufring; // the same buffer ring as chapter 10's server

pub use executor::{spawn, yield_now};
pub use op::{Done, Op};

use driver::{Driver, DRIVER, STATS};
use std::future::Future;

const BGID: u16 = 3;

/// Settings for each thread's ring.
#[derive(Clone, Copy)]
pub struct Config {
    pub entries: u32, // SQ size; the CQ gets four times as many
    pub nbufs: u16,   // provided buffers for recv_select()
    pub bufsz: usize,
    pub defer_taskrun: bool, // IORING_SETUP_DEFER_TASKRUN (chapter 6)
}

impl Default for Config {
    fn default() -> Self {
        Config { entries: 4096, nbufs: 1024, bufsz: 4096, defer_taskrun: true }
    }
}

/// Run `f` on this thread until it returns, with a new ring.
pub fn block_on<T: 'static>(
    cfg: Config,
    thread: usize,
    f: impl Future<Output = T> + 'static,
) -> std::io::Result<T> {
    executor::set_thread(thread + 1);
    let d = Driver::new(cfg)?;
    DRIVER.with(|x| *x.borrow_mut() = Some(d));
    let out = executor::root(f);
    loop {
        executor::run_ready();
        if let Some(v) = out.borrow_mut().take() {
            return Ok(v);
        }
        turn()?;
    }
}

/// One turn of the event loop: submit what the tasks queued, wait for at
/// least one completion, and wake the tasks whose operations finished.
fn turn() -> std::io::Result<()> {
    driver::with(|d| {
        assert!(d.in_flight > 0, "deadlock: every task waits, no I/O");
        d.bufs.publish();
        match d.ring.submit_and_wait(1) {
            Err(e) if e.raw_os_error() != Some(libc::EINTR) => return Err(e),
            _ => {}
        }
        STATS.with(|s| s.enters.set(s.enters.get() + 1));
        // Copy the CQEs out first: complete() needs the whole driver.
        let cqes: Vec<_> = d.ring.completion().collect();
        STATS.with(|s| s.cqes.set(s.cqes.get() + cqes.len() as u64));
        for c in cqes {
            d.complete(c);
        }
        Ok(())
    })
}

/// Thread per core: start `n` threads, pin thread i to CPU i (when `pin`),
/// give each its own ring, and run `f(i)` on each.
pub fn start<F, Fut>(n: usize, pin: bool, cfg: Config, f: F)
where
    F: Fn(usize) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = ()> + 'static,
{
    let f = std::sync::Arc::new(f);
    let threads: Vec<_> = (0..n)
        .map(|i| {
            let f = f.clone();
            std::thread::spawn(move || {
                if pin {
                    pin_to_cpu(i);
                }
                block_on(cfg, i, f(i)).expect("runtime")
            })
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
}

fn pin_to_cpu(cpu: usize) {
    // Safety: a zeroed cpu_set_t is valid; the call only reads it.
    unsafe {
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        libc::CPU_SET(cpu, &mut set);
        libc::sched_setaffinity(0, std::mem::size_of_val(&set), &set);
    }
}

/// What this thread's runtime has done so far.
#[derive(Debug)]
pub struct Counters {
    pub enters: u64,       // io_uring_enter calls
    pub cqes: u64,         // completions reaped
    pub dropped: u64,      // futures dropped while their op was in flight
    pub cancels: u64,      // async cancels sent for them
    pub orphans_done: u64, // ... whose CQE has since arrived
    pub orphan_bytes: u64, // bytes those moved through a parked buffer
    pub nobufs: u64,       // recv_select() calls that found the ring empty
}

pub fn stats() -> Counters {
    STATS.with(|s| Counters {
        enters: s.enters.get(),
        cqes: s.cqes.get(),
        dropped: s.orphans.get(),
        cancels: s.cancels.get(),
        orphans_done: s.orphans_done.get(),
        orphan_bytes: s.orphan_bytes.get(),
        nobufs: s.nobufs.get(),
    })
}

/// Turn the async cancel on drop off (to show what it is for) or on.
pub fn set_cancel_on_drop(on: bool) {
    driver::CANCEL_ON_DROP.with(|c| c.set(on));
}

/// For chapter 11's demonstration of the bug only: submit an SQE whose
/// memory the runtime does not own, and poll or abandon it by hand.
pub mod raw {
    use crate::driver::{self, Slot};
    use std::task::{Context, Poll};

    /// Safety: the caller promises the SQE's memory outlives the CQE.
    /// (The naive design in cancelbug breaks this promise on purpose.)
    pub unsafe fn submit(e: io_uring::squeue::Entry) -> usize {
        driver::with(|d| d.submit(e))
    }

    pub fn poll(slot: usize, cx: &mut Context<'_>) -> Poll<i32> {
        driver::with(|d| match &mut d.slots[slot] {
            Slot::Done(res, _) => {
                let res = *res;
                d.release(slot);
                Poll::Ready(res)
            }
            Slot::Waiting(w) => {
                *w = Some(cx.waker().clone());
                Poll::Pending
            }
            _ => unreachable!(),
        })
    }

    /// Forget an operation: its CQE will be ignored when it comes.
    pub fn abandon(slot: usize) {
        driver::with(|d| match d.slots[slot] {
            Slot::Done(..) => d.release(slot),
            _ => d.orphan(slot, Box::new(()), false),
        });
    }
}
