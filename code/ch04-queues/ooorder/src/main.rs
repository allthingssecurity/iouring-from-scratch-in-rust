//! Submit reads in one order, watch them complete in another.
//! Round A: one O_DIRECT read from the disk, two reads the page cache
//! answers, and a NOP. Round B: eight O_DIRECT reads at random offsets.
use rawring::*;
use std::alloc::{alloc_zeroed, Layout};
use std::fs::{File, OpenOptions};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use std::{env, io};

const BLOCK: usize = 4096;

/// O_DIRECT wants the buffer aligned to the device's block size.
fn aligned_buf() -> *mut u8 {
    let layout = Layout::from_size_align(BLOCK, BLOCK).unwrap();
    // Safety: non-zero size. Never freed: the program is short-lived.
    unsafe { alloc_zeroed(layout) }
}

/// A cheap random block number, different every run (xorshift).
fn random_block(state: &mut u64, blocks: u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state % blocks
}

/// Submit everything queued, then reap until `n` CQEs have arrived,
/// printing each with its time since the submit.
fn run(ring: &mut Ring, n: u32, names: &[String]) -> io::Result<()> {
    let start = Instant::now();
    // Safety: every buffer is leaked (aligned_buf) or lives in main.
    let to_submit = unsafe { ring.flush() };
    ring.enter(to_submit, 1, IORING_ENTER_GETEVENTS)?;
    let mut order = Vec::new();
    while order.len() < n as usize {
        while let Some(cqe) = ring.reap() {
            let us = start.elapsed().as_micros();
            let name = &names[cqe.user_data as usize];
            println!("  {:>8} us  user_data {:<2} res {:<5} {name}",
                us, cqe.user_data, cqe.res);
            order.push(cqe.user_data.to_string());
        }
        if order.len() < n as usize {
            ring.enter(0, 1, IORING_ENTER_GETEVENTS)?;
        }
    }
    println!("  completion order: {}", order.join(" "));
    Ok(())
}

fn read(ring: &mut Ring, fd: RawFd, buf: *mut u8, off: u64, ud: u64) {
    let sqe = ring.next_sqe().expect("SQ full");
    prep_rw(sqe, IORING_OP_READ, fd, buf, BLOCK as u32, off, ud);
}

fn main() -> io::Result<()> {
    let mut args = env::args().skip(1);
    let cold = args.next().expect("usage: ooorder COLDFILE WARMFILE");
    let warm = File::open(args.next().expect("WARMFILE"))?;
    let direct = OpenOptions::new().read(true)
        .custom_flags(libc::O_DIRECT).open(&cold)?;
    let blocks = direct.metadata()?.len() / BLOCK as u64;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let mut seed = now.as_nanos() as u64 | 1;
    let mut ring = Ring::new(16)?;
    let (d, w) = (direct.as_raw_fd(), warm.as_raw_fd());

    println!("round A: submitted in the order 1 2 3 4");
    let b = random_block(&mut seed, blocks);
    read(&mut ring, d, aligned_buf(), b * BLOCK as u64, 1);
    read(&mut ring, w, aligned_buf(), 0, 2);
    let nop = ring.next_sqe().expect("SQ full");
    nop.opcode = IORING_OP_NOP;
    nop.user_data = 3;
    read(&mut ring, w, aligned_buf(), 512 * 1024, 4);
    let names = ["", "O_DIRECT read, disk", "buffered read, page cache",
        "NOP", "buffered read, page cache"].map(String::from);
    run(&mut ring, 4, &names)?;

    println!("round B: eight O_DIRECT reads, submitted 1 to 8");
    let mut names = vec![String::new()];
    for ud in 1..=8 {
        let b = random_block(&mut seed, blocks);
        read(&mut ring, d, aligned_buf(), b * BLOCK as u64, ud);
        names.push(format!("block {b}"));
    }
    run(&mut ring, 8, &names)
}
