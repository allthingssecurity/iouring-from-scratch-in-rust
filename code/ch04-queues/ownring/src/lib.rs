//! ownring: a safe API over rawring. A read takes its buffer by value
//! and hands it back with the result, so no one can touch, move or free
//! the buffer while the kernel may still write into it.
use rawring::*;
use std::io;
use std::os::fd::{AsRawFd, BorrowedFd};

/// Names one operation in flight. Dropping it is harmless: the buffer
/// stays with the ring until the kernel is done with it.
#[derive(Debug, PartialEq, Eq, Hash, Clone, Copy)]
pub struct Ticket(pub u64);

/// A finished read: its ticket, its result, and the buffer, back.
pub struct Done {
    pub ticket: Ticket,
    pub res: io::Result<usize>,
    pub buf: Vec<u8>,
}

pub struct OwnRing {
    ring: Ring,
    // Buffers the kernel may be writing into, by user_data. The Vec's
    // heap block does not move when the Vec itself is moved in here.
    slots: Vec<Option<Vec<u8>>>,
    free: Vec<usize>,
    unsubmitted: u32,
}

impl OwnRing {
    pub fn new(entries: u32, cq_entries: u32) -> io::Result<OwnRing> {
        let mut p = Params::default();
        p.flags = IORING_SETUP_CQSIZE;
        p.cq_entries = cq_entries;
        Ok(OwnRing {
            ring: Ring::with_params(entries, p)?,
            slots: Vec::new(),
            free: Vec::new(),
            unsubmitted: 0,
        })
    }

    pub fn in_flight(&self) -> usize {
        self.slots.len() - self.free.len()
    }

    /// Queue a read into `buf`'s spare capacity, at file offset `off`.
    /// The fd needs to stay open only until submit: the kernel takes
    /// its own reference to the file then.
    pub fn read(&mut self, fd: BorrowedFd, mut buf: Vec<u8>, off: u64)
        -> Result<Ticket, Vec<u8>> {
        let Some(sqe) = self.ring.next_sqe() else { return Err(buf) };
        buf.clear();
        let slot = self.free.pop().unwrap_or_else(|| {
            self.slots.push(None);
            self.slots.len() - 1
        });
        let len = buf.capacity() as u32;
        prep_rw(sqe, IORING_OP_READ, fd.as_raw_fd(), buf.as_ptr(), len,
            off, slot as u64);
        self.slots[slot] = Some(buf);
        self.unsubmitted += 1;
        Ok(Ticket(slot as u64))
    }

    /// Tell the kernel about everything queued; wait for `want` CQEs.
    pub fn submit(&mut self, want: u32) -> io::Result<u32> {
        // Safety: every SQE we queued points into a buffer in `slots`,
        // which we keep (and never touch) until its CQE comes back.
        let n = unsafe { self.ring.submit_and_wait(want)? };
        self.unsubmitted = 0;
        Ok(n)
    }

    /// The next finished read, if one is ready.
    pub fn next_done(&mut self) -> Option<Done> {
        loop {
            let cqe = self.ring.reap()?;
            let slot = cqe.user_data as usize;
            // A cancel request's own CQE has no slot behind it.
            let Some(mut buf) = self.slots.get_mut(slot)
                .and_then(Option::take) else { continue };
            self.free.push(slot);
            let res = if cqe.res < 0 {
                Err(io::Error::from_raw_os_error(-cqe.res))
            } else {
                // Safety: the kernel wrote res bytes at the start of buf.
                unsafe { buf.set_len(cqe.res as usize) };
                Ok(cqe.res as usize)
            };
            return Some(Done { ticket: Ticket(slot as u64), res, buf });
        }
    }

    /// Wait for the next finished read.
    pub fn wait(&mut self) -> io::Result<Done> {
        loop {
            if let Some(d) = self.next_done() {
                return Ok(d);
            }
            if self.in_flight() == 0 {
                return Err(io::Error::other("nothing in flight"));
            }
            self.submit(1)?;
        }
    }

    /// Cancel whatever is in flight and wait until the kernel has let
    /// go of every buffer. Drop does this too; returns how many reads
    /// were still in flight.
    pub fn close(&mut self) -> usize {
        let n = self.in_flight();
        if n == 0 {
            return 0;
        }
        if self.unsubmitted > 0 && self.submit(0).is_err() {
            return self.leak();
        }
        if let Some(sqe) = self.ring.next_sqe() {
            sqe.opcode = IORING_OP_ASYNC_CANCEL;
            sqe.op_flags = IORING_ASYNC_CANCEL_ANY;
            sqe.user_data = u64::MAX;
        }
        while self.in_flight() > 0 {
            if self.submit(1).is_err() {
                return self.leak();
            }
            while self.next_done().is_some() {}
        }
        n
    }

    /// Last resort: if we cannot wait, never free what the kernel holds.
    fn leak(&mut self) -> usize {
        let n = self.in_flight();
        for b in self.slots.drain(..).flatten() {
            std::mem::forget(b);
        }
        n
    }
}

impl Drop for OwnRing {
    fn drop(&mut self) {
        self.close();
    }
}
