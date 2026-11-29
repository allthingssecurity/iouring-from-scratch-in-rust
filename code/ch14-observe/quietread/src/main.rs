//! quietread: read a file in 64 KiB chunks, 8 reads in flight, and count
//! the bytes. With --sqpoll a kernel thread picks up our SQEs and we spin
//! on the CQ, so the data path makes no system calls at all.
//! Usage: quietread [--sqpoll] FILE
use io_uring::{opcode, types, IoUring};
use std::{env, fs::File, io, os::fd::AsRawFd};

const CHUNK: usize = 64 * 1024;
const DEPTH: usize = 8;

fn main() -> io::Result<()> {
    let sqpoll = env::args().any(|a| a == "--sqpoll");
    let path = env::args().skip(1).find(|a| !a.starts_with("--"))
        .expect("usage: quietread [--sqpoll] FILE");
    let file = File::open(path)?;
    let size = file.metadata()?.len();
    let fd = types::Fd(file.as_raw_fd());
    let mut ring = if sqpoll {
        // The poller sleeps after 2 s without work; we never let it.
        IoUring::builder().setup_sqpoll(2000).build(16)?
    } else {
        IoUring::new(16)?
    };
    let mut bufs = vec![vec![0u8; CHUNK]; DEPTH];
    let (mut next, mut inflight, mut total, mut reads) = (0u64, 0, 0u64, 0);
    let mut free: Vec<usize> = (0..DEPTH).collect();
    while next < size || inflight > 0 {
        while next < size && !free.is_empty() {
            let i = free.pop().unwrap();
            let sqe = opcode::Read::new(fd, bufs[i].as_mut_ptr(), CHUNK as u32)
                .offset(next)
                .build()
                .user_data(i as u64);
            // Safety: bufs[i] is not touched again until its CQE arrives.
            unsafe { ring.submission().push(&sqe).expect("SQ full") };
            next += CHUNK as u64;
            inflight += 1;
        }
        if sqpoll {
            // No syscall unless the poller needs waking.
            ring.submit()?;
        } else {
            ring.submit_and_wait(1)?;
        }
        let mut cq = ring.completion();
        while let Some(cqe) = cq.next() {
            if cqe.result() < 0 {
                return Err(io::Error::from_raw_os_error(-cqe.result()));
            }
            total += cqe.result() as u64;
            reads += 1;
            inflight -= 1;
            free.push(cqe.user_data() as usize);
        }
        if sqpoll && inflight > 0 {
            std::hint::spin_loop(); // spin on the CQ: still no syscall
        }
    }
    println!("{reads} reads, {total} bytes, sqpoll {sqpoll}");
    Ok(())
}
