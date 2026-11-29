//! Hand a request to another thread's shard and get the answer back, the
//! way a thread-per-core store hops to the thread that owns a key. Each
//! thread has its own ring; the hop is a Box<Hop> whose ownership moves
//! with the message. Four ways to carry it:
//!   msgring   IORING_OP_MSG_RING puts the pointer into the other ring's CQ
//!             (msgring-spin: both threads poll their CQ and never sleep)
//!   futex     pointer in a shared slot, IORING_OP_FUTEX_WAKE / FUTEX_WAIT
//!   eventfd   pointer in a shared slot, a WRITE to the other's eventfd
//!             (eventfd-blocking: the same without EFD_NONBLOCK)
//!   futex-sys the same as futex, with plain futex(2) calls and no ring
//! RINGS is plain (default flags) or defer (SINGLE_ISSUER, DEFER_TASKRUN).
//! Usage: shardhop MODE [ROUND_TRIPS] [RINGS]
use io_uring::{opcode, squeue::Flags, types::Fd, IoUring};
use std::collections::HashMap;
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicPtr, AtomicU32, Ordering::*};
use std::sync::{Arc, Barrier};
use std::{env, ptr::null_mut, thread, time::Instant};

struct Hop { key: u64, val: u64, old: Option<u64> }

// FUTEX2_SIZE_U32 | FUTEX2_PRIVATE, and "any bit" as the wake mask.
const FUTEX2: u32 = 0x02 | 128;
const ANY: u64 = u32::MAX as u64;

#[derive(Default)]
struct Shared {
    slot: [AtomicPtr<Hop>; 2], // slot[i]: a message for side i
    bell: [AtomicU32; 2],      // bell[i] = 1: side i has a message
    efd: [i32; 2],
    ring_fd: [i32; 2],
}

struct Side { me: usize, ring: Option<IoUring>, sh: Arc<Shared>, mode: String }

impl Side {
    fn ring(&mut self) -> &mut IoUring { self.ring.as_mut().unwrap() }

    fn push(&mut self, e: io_uring::squeue::Entry) {
        // Safety: the SQEs point at Shared (kept alive by the Arc) or at
        // a local of recv() that we wait for before returning.
        unsafe { self.ring().submission().push(&e).unwrap() };
    }

    fn send(&mut self, h: *mut Hop) {
        let (to, sh) = (1 - self.me, self.sh.clone());
        let skip = Flags::SKIP_SUCCESS; // no CQE for the sender
        match self.mode.as_str() {
            "msgring" | "msgring-spin" => self.push(opcode::MsgRingData::new(
                Fd(sh.ring_fd[to]), 0, h as u64, None).build().flags(skip)),
            "eventfd" | "eventfd-blocking" => {
                sh.slot[to].store(h, Release);
                static ONE: u64 = 1;
                self.push(opcode::Write::new(Fd(sh.efd[to]),
                    &ONE as *const u64 as *const u8, 8).build().flags(skip));
            }
            m => {
                sh.slot[to].store(h, Release);
                sh.bell[to].store(1, Release);
                let bell = sh.bell[to].as_ptr();
                if m == "futex" {
                    self.push(opcode::FutexWake::new(bell, 1, ANY, FUTEX2)
                        .build().flags(skip));
                } else {
                    unsafe { libc::syscall(libc::SYS_futex, bell,
                        libc::FUTEX_WAKE | libc::FUTEX_PRIVATE_FLAG, 1) };
                }
            }
        }
    }

    // Wait for a message; whatever send() queued is submitted on the way.
    fn recv(&mut self) -> *mut Hop {
        let (me, sh) = (self.me, self.sh.clone());
        let mut n = 0u64;
        loop {
            match self.mode.as_str() {
                "msgring" => {}
                "msgring-spin" => {
                    self.ring().submit().unwrap(); // send, but do not wait
                    loop {
                        if let Some(c) = self.ring().completion().next() {
                            return c.user_data() as *mut Hop;
                        }
                        std::hint::spin_loop();
                    }
                }
                "eventfd" | "eventfd-blocking" => self.push(opcode::Read::new(
                    Fd(sh.efd[me]),
                    &mut n as *mut u64 as *mut u8, 8).build()),
                m => {
                    if sh.bell[me].swap(0, Acquire) == 1 {
                        return sh.slot[me].swap(null_mut(), Acquire);
                    }
                    let bell = sh.bell[me].as_ptr();
                    if m == "futex-sys" {
                        let op = libc::FUTEX_WAIT | libc::FUTEX_PRIVATE_FLAG;
                        let forever = 0usize; // a null timeout
                        unsafe { libc::syscall(libc::SYS_futex, bell, op, 0,
                                               forever) };
                        continue;
                    }
                    // Sleeps only while the bell still reads 0.
                    self.push(opcode::FutexWait::new(bell, 0, ANY, FUTEX2)
                        .build());
                }
            }
            self.ring().submit_and_wait(1).unwrap();
            let c = self.ring().completion().next().unwrap();
            let r = c.result();
            assert!(r >= 0 || r == -libc::EAGAIN, "CQE result {r}");
            match self.mode.as_str() {
                "msgring" => return c.user_data() as *mut Hop,
                "eventfd" | "eventfd-blocking" => {
                    return sh.slot[me].swap(null_mut(), Acquire)
                }
                _ => {} // woken (0) or bell already rung (-EAGAIN): look
            }
        }
    }
}

fn pin(cpu: usize) {
    unsafe {
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        libc::CPU_SET(cpu, &mut set);
        libc::sched_setaffinity(0, size_of::<libc::cpu_set_t>(), &set);
    }
}

fn main() -> std::io::Result<()> {
    let mode = env::args().nth(1).unwrap_or("msgring".into());
    let n: u64 = env::args().nth(2).map_or(200_000, |s| s.parse().unwrap());
    let defer = env::args().nth(3).is_some_and(|s| s == "defer");
    let ring = || {
        let mut b = IoUring::builder();
        if defer {
            // Disabled until its own thread enables it and so owns it.
            b.setup_single_issuer().setup_defer_taskrun().setup_r_disabled();
        }
        b.build(8)
    };
    let rings = [ring()?, ring()?];
    // Without EFD_NONBLOCK, io_uring cannot write the eventfd inline and
    // hands every WRITE to an io-wq worker (section 13.4).
    let blocking = mode == "eventfd-blocking";
    let efd_flags = if blocking { 0 } else { libc::EFD_NONBLOCK };
    let mut sh = Shared::default();
    for i in 0..2 {
        sh.ring_fd[i] = rings[i].as_raw_fd();
        sh.efd[i] = unsafe { libc::eventfd(0, efd_flags) };
    }
    let sh = Arc::new(sh);
    let [r0, r1] = rings;
    let mut client = Side { me: 0, ring: Some(r0), sh: sh.clone(),
                            mode: mode.clone() };
    let mut shard = Side { me: 1, ring: Some(r1), sh, mode: mode.clone() };
    // MSG_RING to a ring that is still disabled fails with EBADFD.
    let ready = Arc::new(Barrier::new(2));
    let ready2 = ready.clone();
    let owner = thread::spawn(move || {
        pin(1);
        if defer {
            shard.ring().submitter().register_enable_rings().unwrap();
        }
        ready2.wait();
        let mut map = HashMap::new(); // only this thread touches it
        loop {
            let p = shard.recv();
            if p.is_null() {
                return map.len();
            }
            // Safety: the client gave up the Box when it sent p.
            let h = unsafe { &mut *p };
            h.old = map.insert(h.key, h.val);
            shard.send(p);
        }
    });
    pin(0);
    if defer {
        client.ring().submitter().register_enable_rings()?;
    }
    ready.wait();
    let t0 = Instant::now();
    let mut sum = 0;
    for i in 0..n {
        let h = Box::new(Hop { key: i % 1000, val: i, old: None });
        client.send(Box::into_raw(h));
        // Safety: the shard sent the pointer back, so the Box is ours again.
        let h = unsafe { Box::from_raw(client.recv()) };
        sum += h.old.unwrap_or(0);
    }
    let dt = t0.elapsed();
    client.send(null_mut()); // tells the shard to stop
    client.ring().submit()?; // a send() may sit in the SQ until submitted
    let keys = owner.join().unwrap();
    let rings = if defer { "defer" } else { "plain" };
    println!("{mode:<16} {rings:<5} {n} round trips, {:6.0} ns each \
              ({keys} keys, sum {sum})", dt.as_nanos() as f64 / n as f64);
    Ok(())
}
