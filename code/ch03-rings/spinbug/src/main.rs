//! Wait for a CQE by spinning on the CQ tail, once with an atomic load
//! and once with a plain one. The kernel posts the CQE after 100 ms.
use rawring::*;
use std::sync::atomic::{AtomicU32, Ordering::Acquire};
use std::time::{Duration, Instant};
use std::{env, process, thread};

#[repr(C)]
struct Timespec {
    sec: i64,
    nsec: i64,
}

#[inline(never)]
fn spin_atomic(tail: &AtomicU32, seen: u32) {
    while tail.load(Acquire) == seen {}
}

#[inline(never)]
unsafe fn spin_plain(tail: *const u32, seen: u32) {
    while *tail == seen {}
}

fn main() {
    let mode = env::args().nth(1).unwrap_or("atomic".into());
    let mut ring = Ring::new(4).expect("io_uring_setup");
    let ts = Timespec { sec: 0, nsec: 100_000_000 };
    let sqe = ring.next_sqe().unwrap();
    sqe.opcode = IORING_OP_TIMEOUT;
    sqe.addr = &ts as *const Timespec as u64;
    sqe.len = 1;
    sqe.user_data = 7;
    // Safety: ts lives to the end of main, past the CQE.
    let n = unsafe { ring.flush() };
    ring.enter(n, 0, 0).expect("io_uring_enter"); // submit, don't wait
    let tail = ring.cq_tail_ptr();
    let addr = tail as usize; // raw pointers are not Send
    let m = mode.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_secs(2));
        // Safety: the ring (and its mapping) outlives this thread,
        // because process::exit ends both.
        let t = unsafe { &*(addr as *const AtomicU32) }.load(Acquire);
        println!("{m}: still spinning after 2 s, but the CQ tail is {t}");
        process::exit(1);
    });
    let start = Instant::now();
    if mode == "plain" {
        // Safety: tail points into the live CQ ring mapping.
        unsafe { spin_plain(tail, 0) };
    } else {
        // Safety: as above; AtomicU32 has the same layout as u32.
        spin_atomic(unsafe { &*(tail as *const AtomicU32) }, 0);
    }
    let waited = start.elapsed();
    let cqe = ring.reap().expect("tail moved, so a CQE is there");
    println!("{mode}: saw the CQE after {waited:.1?}: user_data {} res {}",
        cqe.user_data, cqe.res);
}
