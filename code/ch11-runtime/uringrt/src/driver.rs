//! The ring and the table of operations in flight. An operation's slot
//! number is its user_data, so a CQE finds its slot, and the slot holds the
//! waker of the task that waits for it.
use io_uring::{cqueue, opcode, squeue, IoUring};
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::task::Waker;

use crate::bufring::BufRing;

const CANCEL: u64 = u64::MAX; // user_data of our cancel requests

pub(crate) enum Slot {
    Free,
    /// Submitted; the waker of whoever polled it last.
    Waiting(Option<Waker>),
    /// The CQE arrived before anyone polled again.
    Done(i32, u32),
    /// The future was dropped first. The slot now owns its buffer (or
    /// timespec), and frees it when the kernel's CQE finally arrives.
    Orphan(Box<dyn Any>),
}

pub(crate) struct Driver {
    pub(crate) ring: IoUring,
    pub(crate) slots: Vec<Slot>,
    free: Vec<usize>,
    pub(crate) bufs: BufRing,
    pub(crate) in_flight: usize,
}

#[derive(Default)]
pub(crate) struct Stats {
    pub enters: Cell<u64>,
    pub cqes: Cell<u64>,
    pub orphans: Cell<u64>,
    pub cancels: Cell<u64>,
    pub orphans_done: Cell<u64>,
    pub orphan_bytes: Cell<u64>, // moved by operations nobody awaited
    pub nobufs: Cell<u64>,       // receives that found the ring empty
}

thread_local! {
    pub(crate) static DRIVER: RefCell<Option<Driver>> =
        const { RefCell::new(None) };
    pub(crate) static STATS: Stats = Stats::default();
    /// The fix for dropped futures has two halves: keep the buffer (always)
    /// and ask the kernel to stop (this switch, for chapter 11's demo).
    pub(crate) static CANCEL_ON_DROP: Cell<bool> = const { Cell::new(true) };
}

pub(crate) fn with<R>(f: impl FnOnce(&mut Driver) -> R) -> R {
    DRIVER.with(|d| f(d.borrow_mut().as_mut().expect("no runtime here")))
}

impl Driver {
    pub(crate) fn new(cfg: crate::Config) -> std::io::Result<Driver> {
        let mut b = IoUring::builder();
        b.setup_single_issuer().setup_cqsize(cfg.entries * 4);
        if cfg.defer_taskrun {
            b.setup_defer_taskrun();
        } else {
            b.setup_coop_taskrun();
        }
        let ring = b.build(cfg.entries)?;
        let bufs = BufRing::new(&ring, crate::BGID, cfg.nbufs, cfg.bufsz)?;
        Ok(Driver { ring, slots: Vec::new(), free: Vec::new(), bufs,
            in_flight: 0 })
    }

    /// Put an SQE in the ring and give it a slot. Submission happens later,
    /// once per turn of the event loop, for every SQE queued by then.
    ///
    /// Safety: whatever the SQE points to must stay valid until its CQE.
    pub(crate) unsafe fn submit(&mut self, e: squeue::Entry) -> usize {
        let i = self.free.pop().unwrap_or_else(|| {
            self.slots.push(Slot::Free);
            self.slots.len() - 1
        });
        self.slots[i] = Slot::Waiting(None);
        self.in_flight += 1;
        self.push(e.user_data(i as u64));
        i
    }

    unsafe fn push(&mut self, e: squeue::Entry) {
        while self.ring.submission().push(&e).is_err() {
            self.ring.submit().expect("submit");
        }
    }

    pub(crate) fn release(&mut self, i: usize) {
        self.slots[i] = Slot::Free;
        self.free.push(i);
    }

    /// The future for slot `i` was dropped before its CQE came.
    pub(crate) fn orphan(&mut self, i: usize, keep: Box<dyn Any>,
        cancel: bool) {
        self.slots[i] = Slot::Orphan(keep);
        STATS.with(|s| s.orphans.set(s.orphans.get() + 1));
        if cancel {
            STATS.with(|s| s.cancels.set(s.cancels.get() + 1));
            let e = opcode::AsyncCancel::new(i as u64).build();
            // Safety: a cancel request points at no memory of ours.
            unsafe { self.push(e.user_data(CANCEL)) };
        }
    }

    /// Hand each CQE to its slot and wake the task waiting on it.
    pub(crate) fn complete(&mut self, cqe: cqueue::Entry) {
        let (ud, res, flags) = (cqe.user_data(), cqe.result(), cqe.flags());
        if ud == CANCEL {
            return; // the cancel's own result; the target's CQE follows
        }
        let i = ud as usize;
        self.in_flight -= 1;
        match std::mem::replace(&mut self.slots[i], Slot::Done(res, flags)) {
            Slot::Waiting(w) => {
                if let Some(w) = w {
                    w.wake();
                }
            }
            Slot::Orphan(keep) => {
                let keep_is_buffer = keep.is::<Vec<u8>>()
                    || cqueue::buffer_select(flags).is_some();
                // Now the kernel is done with it, the buffer may go. A
                // receive that picked a ring buffer gives it back.
                drop(keep);
                STATS.with(|s| {
                    s.orphans_done.set(s.orphans_done.get() + 1);
                    if res > 0 && keep_is_buffer {
                        s.orphan_bytes.set(s.orphan_bytes.get() + res as u64);
                    }
                });
                if let Some(bid) = cqueue::buffer_select(flags) {
                    self.bufs.push(bid);
                }
                self.release(i);
            }
            _ => unreachable!("CQE for slot {i} that was not in flight"),
        }
    }
}
