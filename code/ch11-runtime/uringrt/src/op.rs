//! One future per io_uring operation. The future owns everything the
//! kernel may touch (the buffer, the timespec) and gives it back with the
//! result, so the borrow checker never has to reason about the kernel.
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

use crate::driver::{self, Slot, CANCEL_ON_DROP};
use io_uring::squeue;

pub struct Op<T: 'static> {
    slot: usize,
    data: Option<T>, // None once the result has been handed out
}

/// What a finished operation returns: the CQE's result and flags, and the
/// resources that went in.
pub struct Done<T> {
    pub res: i32,
    pub flags: u32,
    pub data: T,
}

impl<T: 'static> Op<T> {
    /// Safety: the SQE may point only into `data` (or into memory that
    /// lives forever), because `data` is what we keep alive for it.
    pub unsafe fn new(e: squeue::Entry, data: T) -> Op<T> {
        let slot = driver::with(|d| d.submit(e));
        Op { slot, data: Some(data) }
    }
}

impl<T: 'static> Future for Op<T> {
    type Output = Done<T>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Done<T>> {
        // Safety: Op is never moved out of; we only touch its fields.
        let me = unsafe { self.get_unchecked_mut() };
        driver::with(|d| match &mut d.slots[me.slot] {
            Slot::Done(res, flags) => {
                let (res, flags) = (*res, *flags);
                d.release(me.slot);
                Poll::Ready(Done { res, flags, data: me.data.take().unwrap() })
            }
            Slot::Waiting(w) => {
                *w = Some(cx.waker().clone());
                Poll::Pending
            }
            _ => unreachable!(),
        })
    }
}

impl<T: 'static> Drop for Op<T> {
    fn drop(&mut self) {
        let Some(data) = self.data.take() else { return }; // finished
        let mut data = Some(data);
        let _ = driver::DRIVER.try_with(|d| {
            let mut d = d.borrow_mut();
            let Some(d) = d.as_mut() else { return };
            let data = data.take().unwrap();
            match d.slots[self.slot] {
                // Completed, never polled: the kernel is done, free it all
                // (and give back a ring buffer the receive may have taken).
                Slot::Done(_, flags) => {
                    if let Some(bid) = io_uring::cqueue::buffer_select(flags) {
                        d.bufs.push(bid);
                    }
                    d.release(self.slot);
                }
                // Still in flight: the slot keeps `data` until the CQE.
                _ => {
                    let cancel = CANCEL_ON_DROP.with(|c| c.get());
                    d.orphan(self.slot, Box::new(data), cancel)
                }
            }
        });
        // No runtime left on this thread: the kernel may still write into
        // `data`, so leaking it is the only safe choice.
        std::mem::forget(data);
    }
}
