//! kvring on io_uring: one ring per thread, each with its own listening
//! socket on the same port. A multishot accept brings every new client, a
//! multishot receive per client fills buffers from a buffer ring, and one
//! send per client is in flight at a time, which keeps replies in order.
//! Usage: kvring-uring [ADDR] [-t THREADS] [--zc | --zc-fixed | --fixed]
//!   --zc        IORING_OP_SEND_ZC from the client's reply buffer
//!   --zc-fixed  SEND_ZC from registered buffers (copied into a slot)
//!   --fixed     plain SEND from registered buffers
mod bufring;

use bufring::BufRing;
use io_uring::{cqueue, opcode, squeue, types, IoUring};
use kvcore::Store;
use std::os::fd::{IntoRawFd, RawFd};
use std::sync::Arc;

const ACCEPT: u64 = 1 << 56;
const RECV: u64 = 2 << 56;
const SEND: u64 = 3 << 56;
const BGID: u16 = 7; // our buffer group
const NBUFS: u16 = 1024; // per thread
const BUFSZ: usize = 4096;
const SLOT: usize = 128 * 1024; // registered send slot (--zc-fixed, --fixed)
const NSLOTS: usize = 64;

#[derive(Clone, Copy, PartialEq)]
enum SendMode { Plain, Zc, ZcFixed, Fixed }

#[derive(Default)]
struct Conn {
    fd: RawFd,
    pending: Vec<u8>, // a command cut in half by the network
    out: Vec<u8>,     // the replies being sent
    next: Vec<u8>,    // replies made while a send is in flight
    sent: usize,      // bytes of `out` the kernel has taken
    sending: bool,
    notif: bool,      // SEND_ZC: kernel still holds the pages
    slot: Option<usize>, // registered slot used by this send
    recv: bool,       // a multishot receive is armed
    closing: bool,
}

#[derive(Default, Debug)]
struct Stats {
    enters: u64,
    cqes: u64,
    recvs: u64,
    sends: u64,
    partial_sends: u64,
    enobufs: u64,
    rearms: u64,
    zc_notifs: u64,
    zc_copied: u64, // SEND_ZC fell back to copying (REPORT_USAGE says so)
    max_conns: usize,
}

// From the kernel's uapi io_uring.h: send from a registered buffer; ask
// SEND_ZC to say in its notification whether it had to copy after all.
const IORING_RECVSEND_FIXED_BUF: u16 = 1 << 2;
const IORING_SEND_ZC_REPORT_USAGE: u16 = 1 << 3;
const IORING_NOTIF_USAGE_ZC_COPIED: i32 = 1 << 31;

struct Server<'a> {
    id: usize,
    ring: IoUring,
    bufs: BufRing,
    conns: Vec<Option<Conn>>,
    free: Vec<usize>,
    open: usize,
    lfd: RawFd,
    store: &'a Store,
    mode: SendMode,
    slots: Vec<u8>, // registered buffer 0, cut into NSLOTS slots
    free_slots: Vec<usize>,
    st: Stats,
}

fn main() -> std::io::Result<()> {
    let addr = kvnet::addr("0.0.0.0:6397");
    let threads: usize = kvnet::opt("-t").map_or(2, |t| t.parse().unwrap());
    let mode = if kvnet::has("--zc") { SendMode::Zc }
        else if kvnet::has("--zc-fixed") { SendMode::ZcFixed }
        else if kvnet::has("--fixed") { SendMode::Fixed }
        else { SendMode::Plain };
    let store = Arc::new(Store::default());
    eprintln!("kvring-uring listening on {addr}, {threads} threads");
    let workers: Vec<_> = (0..threads)
        .map(|id| {
            let (addr, store) = (addr.clone(), store.clone());
            std::thread::spawn(move || -> std::io::Result<()> {
                Server::new(id, &addr, &store, mode)?.run()
            })
        })
        .collect();
    for w in workers {
        w.join().unwrap()?;
    }
    Ok(())
}

impl<'a> Server<'a> {
    fn new(id: usize, addr: &str, store: &'a Store, mode: SendMode)
        -> std::io::Result<Self> {
        // One thread submits and reaps (SINGLE_ISSUER), and the kernel
        // runs completion work only when we enter to wait (DEFER_TASKRUN):
        // chapter 6 measures both.
        let ring = IoUring::builder()
            .setup_single_issuer()
            .setup_defer_taskrun()
            .setup_cqsize(16384)
            .build(4096)?;
        let bufs = BufRing::new(&ring, BGID, NBUFS, BUFSZ)?;
        let slots = vec![0u8; NSLOTS * SLOT];
        if mode == SendMode::ZcFixed || mode == SendMode::Fixed {
            let iov = libc::iovec {
                iov_base: slots.as_ptr() as *mut _,
                iov_len: slots.len(),
            };
            // Safety: `slots` is never resized or freed while the ring
            // lives; the kernel pins its pages once, here.
            unsafe { ring.submitter().register_buffers(&[iov])? };
        }
        let lfd = kvnet::listener(addr, 4096)?.into_raw_fd();
        Ok(Server { id, ring, bufs, conns: Vec::new(), free: Vec::new(),
            open: 0, lfd, store, mode, slots,
            free_slots: (0..NSLOTS).collect(), st: Stats::default() })
    }

    fn push(&mut self, e: squeue::Entry) {
        // Safety: every SQE we build points into memory that stays put
        // until its last CQE: a Conn's `out` (not touched while sending),
        // the buffer ring, the registered slots.
        unsafe {
            while self.ring.submission().push(&e).is_err() {
                self.ring.submit().expect("submit");
            }
        }
    }

    fn arm_accept(&mut self) {
        let e = opcode::AcceptMulti::new(types::Fd(self.lfd)).build();
        self.push(e.user_data(ACCEPT));
    }

    fn arm_recv(&mut self, i: usize) {
        let c = self.conns[i].as_mut().unwrap();
        c.recv = true;
        let e = opcode::RecvMulti::new(types::Fd(c.fd), BGID).build();
        self.push(e.user_data(RECV | i as u64));
    }

    fn run(&mut self) -> std::io::Result<()> {
        self.arm_accept();
        let mut batch: Vec<(u64, i32, u32)> = Vec::with_capacity(16384);
        loop {
            // Buffers recycled since the last enter become visible here,
            // so re-armed receives find them.
            self.bufs.publish();
            match self.ring.submit_and_wait(1) {
                Ok(_) => {}
                Err(e) if e.raw_os_error() == Some(libc::EINTR) => {}
                Err(e) => return Err(e),
            }
            self.st.enters += 1;
            batch.clear();
            batch.extend(self.ring.completion()
                .map(|c| (c.user_data(), c.result(), c.flags())));
            self.st.cqes += batch.len() as u64;
            for &(ud, res, flags) in &batch {
                let i = (ud & 0xffff_ffff) as usize;
                match ud & (0xff << 56) {
                    ACCEPT => self.on_accept(res, flags),
                    RECV => self.on_recv(i, res, flags),
                    SEND => self.on_send(i, res, flags),
                    _ => unreachable!(),
                }
            }
        }
    }

    fn on_accept(&mut self, res: i32, flags: u32) {
        if res >= 0 {
            let _ = kvnet::nodelay(res);
            let i = self.free.pop().unwrap_or_else(|| {
                self.conns.push(None);
                self.conns.len() - 1
            });
            self.conns[i] = Some(Conn { fd: res, ..Default::default() });
            self.open += 1;
            self.st.max_conns = self.st.max_conns.max(self.open);
            self.arm_recv(i);
        } else {
            eprintln!("accept: {}", std::io::Error::from_raw_os_error(-res));
        }
        if !cqueue::more(flags) {
            self.arm_accept(); // the kernel ended the multishot accept
        }
    }

    fn on_recv(&mut self, i: usize, res: i32, flags: u32) {
        let c = self.conns[i].as_mut().unwrap();
        if !cqueue::more(flags) {
            c.recv = false;
        }
        if res > 0 {
            self.st.recvs += 1;
            let bid = cqueue::buffer_select(flags).expect("no buffer id");
            let data = self.bufs.get(bid, res as usize);
            if handle(c, data, self.store).is_err() {
                close_soon(c);
            }
            self.bufs.push(bid); // back to the kernel at the next enter
            if !c.sending && !c.out.is_empty() {
                c.sending = true;
                c.sent = 0;
                self.submit_send(i);
            }
        } else if res == -libc::ENOBUFS {
            self.st.enobufs += 1; // ring was empty: the receive stopped
        } else {
            c.closing = true; // 0: the client closed; < 0: an error
        }
        let c = self.conns[i].as_mut().unwrap();
        if !c.recv && !c.closing {
            self.st.rearms += 1;
            self.arm_recv(i);
        }
        self.maybe_free(i);
    }

    /// Send what is left of `out`. The kernel may take less than all of it
    /// (a partial send), so on_send() calls this again for the rest.
    fn submit_send(&mut self, i: usize) {
        let c = self.conns[i].as_mut().unwrap();
        let (fd, rest) = (types::Fd(c.fd), &c.out[c.sent..]);
        let fixed = matches!(self.mode, SendMode::ZcFixed | SendMode::Fixed);
        let mut slot = c.slot;
        if fixed && slot.is_none() && c.out.len() <= SLOT {
            // Copy the replies into a registered slot, once per reply batch.
            slot = self.free_slots.pop();
            if let Some(s) = slot {
                self.slots[s * SLOT..s * SLOT + c.out.len()]
                    .copy_from_slice(&c.out);
                c.slot = slot;
            }
        }
        let len = rest.len() as u32;
        let e = match (self.mode, slot) {
            (SendMode::Zc, _) | (SendMode::ZcFixed, None) => {
                opcode::SendZc::new(fd, rest.as_ptr(), len)
                    .zc_flags(IORING_SEND_ZC_REPORT_USAGE).build()
            }
            (SendMode::ZcFixed, Some(s)) => {
                let p = self.slots[s * SLOT + c.sent..].as_ptr();
                opcode::SendZc::new(fd, p, len).buf_index(Some(0))
                    .zc_flags(IORING_SEND_ZC_REPORT_USAGE).build()
            }
            (SendMode::Fixed, Some(s)) => {
                // The crate's Send has no buf_index, but buf_group shares
                // its place in the SQE (a union), so this sets it.
                let p = self.slots[s * SLOT + c.sent..].as_ptr();
                opcode::Send::new(fd, p, len)
                    .ioprio(IORING_RECVSEND_FIXED_BUF)
                    .buf_group(0)
                    .build()
            }
            _ => opcode::Send::new(fd, rest.as_ptr(), len).build(),
        };
        self.push(e.user_data(SEND | i as u64));
    }

    fn on_send(&mut self, i: usize, res: i32, flags: u32) {
        let c = self.conns[i].as_mut().unwrap();
        if cqueue::notif(flags) {
            c.notif = false; // SEND_ZC: the kernel let go of our pages
            self.st.zc_notifs += 1;
            if res & IORING_NOTIF_USAGE_ZC_COPIED != 0 {
                self.st.zc_copied += 1;
            }
        } else {
            self.st.sends += 1;
            // SEND_ZC: F_MORE on the result means a notification follows,
            // and until then the bytes must not change.
            c.notif = cqueue::more(flags);
            if res < 0 {
                if res != -libc::EPIPE && res != -libc::ECONNRESET {
                    let e = std::io::Error::from_raw_os_error(-res);
                    eprintln!("send: {e}");
                }
                close_soon(c);
            } else {
                c.sent += res as usize;
            }
        }
        if c.notif {
            return;
        }
        if !c.closing && c.sent < c.out.len() {
            self.st.partial_sends += 1;
            self.submit_send(i);
            return;
        }
        if let Some(s) = c.slot.take() {
            self.free_slots.push(s);
        }
        c.out.clear();
        std::mem::swap(&mut c.out, &mut c.next);
        c.sending = false;
        if !c.closing && !c.out.is_empty() {
            c.sending = true;
            c.sent = 0;
            self.submit_send(i);
        }
        self.maybe_free(i);
    }

    /// Close and forget a client once the kernel holds nothing of it.
    fn maybe_free(&mut self, i: usize) {
        let Some(c) = self.conns[i].as_ref() else { return };
        if !c.closing || c.recv || c.sending {
            return;
        }
        // Safety: no operation on this fd is in flight any more.
        unsafe { libc::close(c.fd) };
        self.conns[i] = None;
        self.free.push(i);
        self.open -= 1;
        if self.open == 0 {
            // One line per benchmark phase: redis-benchmark closes all.
            eprintln!("thread {}: {:?}", self.id, self.st);
            self.st = Stats::default();
        }
    }
}

/// Run the commands in `data` (plus any half command kept from before).
fn handle(c: &mut Conn, data: &[u8], store: &Store) -> Result<(), ()> {
    let out = if c.sending { &mut c.next } else { &mut c.out };
    let exec = |cmd: &_, out: &mut _| {
        store.execute(cmd, out);
    };
    if c.pending.is_empty() {
        let used = kvnet::execute_all(data, out, exec).map_err(drop)?;
        c.pending.extend_from_slice(&data[used..]);
    } else {
        c.pending.extend_from_slice(data);
        let used = kvnet::execute_all(&c.pending, out, exec).map_err(drop)?;
        c.pending.drain(..used);
    }
    Ok(())
}

/// Stop a client: shutdown() ends its multishot receive with a 0 result.
fn close_soon(c: &mut Conn) {
    c.closing = true;
    // Safety: the fd is still open; we only close it in maybe_free().
    unsafe { libc::shutdown(c.fd, libc::SHUT_RDWR) };
}
