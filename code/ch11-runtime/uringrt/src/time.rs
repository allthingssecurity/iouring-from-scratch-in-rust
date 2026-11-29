//! A timer as an io_uring operation (IORING_OP_TIMEOUT), and timeout(),
//! which is where futures get dropped halfway through.
use crate::Op;
use io_uring::{opcode, types};
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

/// Complete after `d`. The kernel answers -ETIME when the time is up.
pub async fn sleep(d: Duration) {
    let ts = Box::new(types::Timespec::from(d));
    let e = opcode::Timeout::new(&*ts as *const _).build();
    // Safety: the SQE points at the boxed timespec, which the Op owns.
    unsafe { Op::new(e, ts) }.await;
}

#[derive(Debug)]
pub struct Elapsed;

/// Run `f` for at most `d`. When the time runs out, `f` is dropped right
/// there, with whatever operation it was waiting for still in the kernel.
pub fn timeout<F: Future>(d: Duration, f: F) -> Timeout<F> {
    Timeout { f: Some(f), timer: Box::pin(sleep(d)) }
}

pub struct Timeout<F> {
    f: Option<F>,
    timer: Pin<Box<dyn Future<Output = ()>>>,
}

impl<F: Future> Future for Timeout<F> {
    type Output = Result<F::Output, Elapsed>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        // Safety: `f` is never moved while pinned; we drop it in place.
        let me = unsafe { self.get_unchecked_mut() };
        if let Some(f) = me.f.as_mut() {
            let f = unsafe { Pin::new_unchecked(f) };
            if let Poll::Ready(v) = f.poll(cx) {
                return Poll::Ready(Ok(v)); // the timer is dropped later
            }
        }
        match me.timer.as_mut().poll(cx) {
            Poll::Ready(()) => {
                me.f = None; // drop the unfinished future now
                Poll::Ready(Err(Elapsed))
            }
            Poll::Pending => Poll::Pending,
        }
    }
}
