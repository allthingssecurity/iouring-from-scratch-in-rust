//! Copy SRC to DST with QD blocks in flight, on rustix's io_uring module.
//! rustix gives us typed system calls and the kernel's structs; the ring
//! itself (two mappings, the heads and tails) is ours, as in chapter 3.
//! Usage: qcp-rustix SRC DST [BLOCK_KIB] [QD]
use rustix::io_uring::*;
use rustix::mm::{mmap, MapFlags, ProtFlags};
use std::fs::{File, OpenOptions};
use std::os::fd::{AsRawFd, OwnedFd};
use std::sync::atomic::{AtomicU32, Ordering::*};
use std::{env, ffi::c_void, io, mem::size_of, ptr::null_mut};

struct Ring {
    fd: OwnedFd,
    sq_tail: &'static AtomicU32,
    cq_head: &'static AtomicU32,
    cq_tail: &'static AtomicU32,
    sqes: *mut io_uring_sqe,
    cqes: *const io_uring_cqe,
    sq_mask: u32,
    cq_mask: u32,
    tail: u32,
    pending: u32,
}

impl Ring {
    fn new(entries: u32) -> io::Result<Ring> {
        let mut p = io_uring_params::default();
        // Safety: p is a valid io_uring_params the kernel fills in.
        let fd = unsafe { io_uring_setup(entries, &mut p)? };
        assert!(p.features.contains(IoringFeatureFlags::SINGLE_MMAP));
        let (s, c) = (p.sq_off, p.cq_off);
        let len = (s.array + p.sq_entries * 4)
            .max(c.cqes + p.cq_entries * size_of::<io_uring_cqe>() as u32);
        let n_sqes = p.sq_entries as usize * size_of::<io_uring_sqe>();
        let (rw, sh) = (ProtFlags::READ | ProtFlags::WRITE, MapFlags::SHARED);
        // Safety: fresh mappings of the ring fd at the offsets the kernel
        // defines; we never unmap them, so the 'static references hold.
        unsafe {
            let base = mmap(null_mut(), len as usize, rw, sh, &fd,
                            IORING_OFF_SQ_RING)? as *mut u8;
            let sqes = mmap(null_mut(), n_sqes, rw, sh, &fd,
                            IORING_OFF_SQES)? as *mut io_uring_sqe;
            let at = |off: u32| &*(base.add(off as usize) as *const AtomicU32);
            let array = base.add(s.array as usize) as *mut u32;
            for i in 0..p.sq_entries {
                *array.add(i as usize) = i; // slot i of the SQ is SQE i
            }
            Ok(Ring {
                sq_tail: at(s.tail), cq_head: at(c.head), cq_tail: at(c.tail),
                sq_mask: at(s.ring_mask).load(Relaxed),
                cq_mask: at(c.ring_mask).load(Relaxed),
                cqes: base.add(c.cqes as usize) as *const io_uring_cqe,
                sqes, fd, tail: 0, pending: 0,
            })
        }
    }

    fn push(&mut self, sqe: io_uring_sqe) {
        // Safety: the caller never has more SQEs pending than the ring holds.
        let i = (self.tail & self.sq_mask) as usize;
        unsafe { self.sqes.add(i).write(sqe) };
        self.tail = self.tail.wrapping_add(1);
        self.sq_tail.store(self.tail, Release); // publish the SQE, then tail
        self.pending += 1;
    }

    fn submit_and_wait(&mut self, want: u32) -> io::Result<()> {
        let flags = IoringEnterFlags::GETEVENTS;
        // Safety: every pending SQE points at memory that outlives it.
        unsafe { io_uring_enter(&self.fd, self.pending, want, flags)? };
        self.pending = 0;
        Ok(())
    }

    fn pop(&mut self) -> Option<(u64, i32)> {
        let head = self.cq_head.load(Relaxed);
        if head == self.cq_tail.load(Acquire) {
            return None;
        }
        // Safety: the kernel wrote this CQE before it moved the tail.
        let c = unsafe { &*self.cqes.add((head & self.cq_mask) as usize) };
        let out = (c.user_data.u64_(), c.res);
        self.cq_head.store(head.wrapping_add(1), Release);
        Some(out)
    }
}

struct Slot { buf: Vec<u8>, off: u64, len: usize, have: usize, sent: usize }

fn take(s: &mut Slot, next: &mut u64, size: u64) -> bool {
    if *next >= size {
        return false;
    }
    s.off = *next;
    s.len = s.buf.len().min((size - *next) as usize);
    (s.have, s.sent) = (0, 0);
    *next += s.len as u64;
    true
}

// The same state machine as qcp-uring; only the SQE is built by hand.
fn queue(ring: &mut Ring, s: &mut Slot, i: usize, src: i32, dst: i32) {
    let mut e = io_uring_sqe::default();
    let (fd, at, op) = if s.have < s.len {
        (src, s.have, IoringOp::Read)
    } else {
        (dst, s.sent, IoringOp::Write)
    };
    let ptr = s.buf[at..].as_mut_ptr() as *mut c_void;
    e.opcode = op;
    e.fd = fd;
    e.addr_or_splice_off_in.addr = io_uring_ptr::new(ptr);
    e.len.len = (s.len - at) as u32;
    e.off_or_addr2.off = s.off + at as u64;
    e.user_data = io_uring_user_data::from(i as u64);
    ring.push(e);
}

fn main() -> io::Result<()> {
    let a: Vec<String> = env::args().collect();
    let bs = a.get(3).map_or(128, |s| s.parse().unwrap()) * 1024;
    let qd: usize = a.get(4).map_or(8, |s| s.parse().unwrap());
    let src = File::open(&a[1])?;
    let dst = OpenOptions::new().write(true).create(true).truncate(true)
        .open(&a[2])?;
    let size = src.metadata()?.len();
    let (sfd, dfd) = (src.as_raw_fd(), dst.as_raw_fd());
    let mut slots: Vec<Slot> = (0..qd)
        .map(|_| Slot { buf: vec![0; bs], off: 0, len: 0, have: 0, sent: 0 })
        .collect();
    let mut ring = Ring::new(qd as u32)?;
    let (mut next, mut busy) = (0u64, 0);
    for (i, s) in slots.iter_mut().enumerate() {
        if take(s, &mut next, size) {
            queue(&mut ring, s, i, sfd, dfd);
            busy += 1;
        }
    }
    while busy > 0 {
        ring.submit_and_wait(1)?;
        while let Some((i, res)) = ring.pop() {
            if res <= 0 {
                let e = if res == 0 { 5 } else { -res }; // 0: EIO, file shrank
                return Err(io::Error::from_raw_os_error(e));
            }
            let s = &mut slots[i as usize];
            if s.have < s.len {
                s.have += res as usize;
            } else {
                s.sent += res as usize;
            }
            if s.sent < s.len || take(s, &mut next, size) {
                queue(&mut ring, s, i as usize, sfd, dfd);
            } else {
                busy -= 1;
            }
        }
    }
    Ok(())
}
