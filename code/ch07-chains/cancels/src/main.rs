//! Cancel: by user_data, by file descriptor, everything, and a request the
//! kernel has already started on, which keeps writing into our buffer.
use cqeshow::{errno, reap};
use io_uring::{opcode, squeue::Entry, squeue::Flags, types, IoUring};
use io_uring::types::CancelBuilder;
use std::{fs::File, io::Write, os::fd::AsRawFd, thread, time::Duration};
use std::time::Instant;

const NAMES: &[&str] = &[
    "read pipe A (0)", "read pipe A (1)", "read pipe A (2)",
    "read pipe B (3)", "cancel", "read file (5)", "fsync (6)",
];

fn push(ring: &mut IoUring, sqes: &[Entry]) {
    // Safety: the buffers these SQEs point to are owned by main() and are
    // not touched or freed until their own completion has been reaped.
    unsafe { ring.submission().push_multiple(sqes).expect("SQ full") };
    ring.submit().expect("io_uring_enter");
}

fn pipe() -> i32 {
    let mut p = [0; 2];
    assert_eq!(unsafe { libc::pipe(p.as_mut_ptr()) }, 0);
    p[0] // the write end stays open, so reads wait instead of seeing EOF
}

fn cancel(b: CancelBuilder) -> Entry {
    opcode::AsyncCancel2::new(b).build().user_data(4)
}

fn main() -> std::io::Result<()> {
    let mut ring = IoUring::new(16)?;
    let (a, b) = (types::Fd(pipe()), types::Fd(pipe()));
    let mut bufs = vec![[0u8; 64]; 4];
    let read = |fd, i: usize, p: *mut u8| {
        opcode::Read::new(fd, p, 64).build().user_data(i as u64)
    };

    println!("== cancel by user_data");
    push(&mut ring, &[read(a, 0, bufs[0].as_mut_ptr())]);
    push(&mut ring, &[cancel(CancelBuilder::user_data(0))]);
    reap(&mut ring, 2, NAMES, Instant::now());

    println!("== cancel it again: it is gone");
    push(&mut ring, &[cancel(CancelBuilder::user_data(0))]);
    reap(&mut ring, 1, NAMES, Instant::now());

    println!("== cancel by fd, all of them");
    let sqes: Vec<_> = (0..4)
        .map(|i| read(if i < 3 { a } else { b }, i, bufs[i].as_mut_ptr()))
        .collect();
    push(&mut ring, &sqes);
    push(&mut ring, &[cancel(CancelBuilder::fd(a).all())]);
    reap(&mut ring, 4, NAMES, Instant::now());

    println!("== cancel any request that is left");
    push(&mut ring, &[cancel(CancelBuilder::any())]);
    reap(&mut ring, 2, NAMES, Instant::now());

    // A 32 MiB file that is on disk but not in the page cache, read by an
    // io-wq worker (IOSQE_ASYNC) so the read is running when we cancel.
    let path = "ch07-cold.bin";
    let mut f = File::create(path)?;
    f.write_all(&vec![0xabu8; 32 << 20])?;
    f.sync_all()?;
    let f = File::open(path)?;
    let fd = types::Fd(f.as_raw_fd());
    unsafe { libc::posix_fadvise(fd.0, 0, 0, libc::POSIX_FADV_DONTNEED) };
    let mut big = vec![0u8; 32 << 20];
    println!("== cancel a read that is already running");
    let t0 = Instant::now();
    let rd = opcode::Read::new(fd, big.as_mut_ptr(), big.len() as u32)
        .offset(0).build().flags(Flags::ASYNC).user_data(5);
    push(&mut ring, &[rd]);
    thread::sleep(Duration::from_millis(5));
    push(&mut ring, &[cancel(CancelBuilder::user_data(5))]);
    let got = reap(&mut ring, 2, NAMES, t0);
    let filled = big.iter().filter(|&&x| x == 0xab).count();
    println!("  bytes of our buffer the kernel filled: {filled}");
    for (ud, res) in got {
        if ud == 5 && res < 0 {
            println!("  (the read itself ended with {})", errno(res));
        }
    }

    println!("== cancel an fsync that is already running");
    let mut f = File::create(path)?;
    f.write_all(&vec![1u8; 64 << 20])?;
    let t0 = Instant::now();
    let fsync = opcode::Fsync::new(types::Fd(f.as_raw_fd())).build();
    push(&mut ring, &[fsync.user_data(6)]);
    thread::sleep(Duration::from_millis(5));
    push(&mut ring, &[cancel(CancelBuilder::user_data(6))]);
    reap(&mut ring, 2, NAMES, t0);
    std::fs::remove_file(path)
}
