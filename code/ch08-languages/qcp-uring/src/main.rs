//! Copy SRC to DST with QD blocks in flight. Each slot reads a block into
//! its buffer, then writes the same buffer out. The io-uring crate.
//! Usage: qcp-uring SRC DST [BLOCK_KIB] [QD]
use io_uring::{opcode, types::Fd, IoUring};
use std::fs::{File, OpenOptions};
use std::os::fd::AsRawFd;
use std::{env, io};

struct Slot { buf: Vec<u8>, off: u64, len: usize, have: usize, sent: usize }

// Give the slot the next block of the file, if any is left.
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

// A slot reads until it has the whole block, then writes until all is sent.
fn queue(ring: &mut IoUring, s: &mut Slot, i: usize, src: Fd, dst: Fd) {
    let e = if s.have < s.len {
        let b = &mut s.buf[s.have..s.len];
        opcode::Read::new(src, b.as_mut_ptr(), b.len() as u32)
            .offset(s.off + s.have as u64).build()
    } else {
        let b = &s.buf[s.sent..s.len];
        opcode::Write::new(dst, b.as_ptr(), b.len() as u32)
            .offset(s.off + s.sent as u64).build()
    };
    // Safety: the buffer lives in `slots`, which main keeps until every
    // SQE has completed; a slot has one SQE in flight at a time and is not
    // touched again until its CQE arrives.
    unsafe { ring.submission().push(&e.user_data(i as u64)).unwrap() };
}

fn main() -> io::Result<()> {
    let a: Vec<String> = env::args().collect();
    let bs = a.get(3).map_or(128, |s| s.parse().unwrap()) * 1024;
    let qd: usize = a.get(4).map_or(8, |s| s.parse().unwrap());
    let src = File::open(&a[1])?;
    let dst = OpenOptions::new().write(true).create(true).truncate(true)
        .open(&a[2])?;
    let size = src.metadata()?.len();
    let (sfd, dfd) = (Fd(src.as_raw_fd()), Fd(dst.as_raw_fd()));
    let mut slots: Vec<Slot> = (0..qd)
        .map(|_| Slot { buf: vec![0; bs], off: 0, len: 0, have: 0, sent: 0 })
        .collect();
    let mut ring = IoUring::new(qd as u32)?;
    let (mut next, mut busy) = (0u64, 0);
    for (i, s) in slots.iter_mut().enumerate() {
        if take(s, &mut next, size) {
            queue(&mut ring, s, i, sfd, dfd);
            busy += 1;
        }
    }
    while busy > 0 {
        ring.submit_and_wait(1)?;
        loop {
            // The CQ borrow ends with this statement; queue() needs the ring.
            let Some(c) = ring.completion().next() else { break };
            let (i, res) = (c.user_data() as usize, c.result());
            if res <= 0 {
                let e = if res == 0 { 5 } else { -res }; // 0: EIO, file shrank
                return Err(io::Error::from_raw_os_error(e));
            }
            let s = &mut slots[i];
            if s.have < s.len {
                s.have += res as usize;
            } else {
                s.sent += res as usize;
            }
            if s.sent < s.len || take(s, &mut next, size) {
                queue(&mut ring, s, i, sfd, dfd);
            } else {
                busy -= 1;
            }
        }
    }
    Ok(())
}
