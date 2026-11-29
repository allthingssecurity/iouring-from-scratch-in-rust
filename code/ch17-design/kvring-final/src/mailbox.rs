//! Handing a command to the thread that owns its key, and the reply back.
//! Each thread has a queue and an eventfd; a task on each thread keeps an
//! IORING_OP_READ of its eventfd in the ring, so a message wakes the ring
//! like any other completion. (Chapter 13 measured MSG_RING for this; our
//! runtime does not expose its ring's descriptor, and chapter 13 found the
//! eventfd within 12% of MSG_RING.)
use kvcore::Command;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::os::fd::RawFd;
use std::sync::Mutex;
use std::task::{Poll, Waker};
use uringrt::Op;

/// A command travelling to its key's owner and back with the reply.
pub struct Hop {
    pub from: usize,     // the thread whose client waits
    pub id: u64,         // the waiting client's ticket on that thread
    pub cmd: Command,
    pub raw: Vec<u8>,    // the command's bytes, for the owner's log
    pub out: Vec<u8>,    // the reply, filled in by the owner
    pub waker: Option<Waker>, // only ever woken on thread `from`
}

pub enum Msg {
    Run(Box<Hop>),  // to the owner: run it, make it durable, send it back
    Done(Box<Hop>), // back to the client's thread
}

pub struct Mailbox {
    q: Mutex<VecDeque<Msg>>,
    efd: RawFd,
}

impl Mailbox {
    pub fn new() -> Mailbox {
        // EFD_NONBLOCK: chapter 13 found a blocking eventfd sends every
        // io_uring access to io-wq.
        // Safety: plain system call; we own the descriptor from now on.
        let efd = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK) };
        assert!(efd >= 0, "eventfd");
        Mailbox { q: Mutex::new(VecDeque::new()), efd }
    }

    /// Queue `m` and ring the owner's bell (one write(2) per message).
    pub fn send(&self, m: Msg) {
        self.q.lock().unwrap().push_back(m);
        let one = 1u64;
        // Safety: writes 8 bytes from `one`, which outlives the call.
        unsafe { libc::write(self.efd, &one as *const u64 as *const _, 8) };
    }

    /// Wait for the bell, then take everything queued.
    pub async fn recv(&self) -> Vec<Msg> {
        let buf = vec![0u8; 8];
        let e = io_uring::opcode::Read::new(io_uring::types::Fd(self.efd),
            buf.as_ptr() as *mut u8, 8).build();
        // Safety: the read points into `buf`, which the Op owns.
        let _ = unsafe { Op::new(e, buf) }.await;
        self.q.lock().unwrap().drain(..).collect()
    }
}

thread_local! {
    // Replies that came back, by ticket, until their client polls.
    static BACK: RefCell<HashMap<u64, Box<Hop>>> = RefCell::default();
    static NEXT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

pub fn ticket() -> u64 {
    NEXT.with(|n| { n.set(n.get() + 1); n.get() })
}

/// Called on the client's thread when its hop comes back.
pub fn arrived(mut h: Box<Hop>) {
    let w = h.waker.take();
    BACK.with(|b| b.borrow_mut().insert(h.id, h));
    if let Some(w) = w {
        w.wake();
    }
}

/// Send `h` to `owner` and wait for it to come back with its reply.
pub async fn hop(owner: &Mailbox, mut h: Box<Hop>) -> Box<Hop> {
    let id = h.id;
    let mut sent = false;
    std::future::poll_fn(move |cx| {
        if !sent {
            sent = true;
            h.waker = Some(cx.waker().clone());
            let h = std::mem::replace(&mut h, Box::new(Hop::empty()));
            owner.send(Msg::Run(h));
            return Poll::Pending;
        }
        match BACK.with(|b| b.borrow_mut().remove(&id)) {
            Some(h) => Poll::Ready(h),
            None => Poll::Pending,
        }
    })
    .await
}

impl Hop {
    fn empty() -> Hop {
        Hop { from: 0, id: 0, cmd: Vec::new(), raw: Vec::new(),
              out: Vec::new(), waker: None }
    }
}
