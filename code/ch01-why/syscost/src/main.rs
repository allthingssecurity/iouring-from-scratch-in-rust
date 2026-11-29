//! What one system call costs on this machine, and what an io_uring NOP
//! costs when we enter the kernel once per NOP and once per 32 NOPs.
use io_uring::{opcode, IoUring};
use std::time::Instant;

const N: u32 = 1_000_000;

fn ns_per_op(start: Instant) -> f64 {
    start.elapsed().as_nanos() as f64 / N as f64
}

fn nops(ring: &mut IoUring, batch: u32) -> f64 {
    let start = Instant::now();
    for _ in 0..N / batch {
        for _ in 0..batch {
            let nop = opcode::Nop::new().build();
            // Safety: a NOP points at no memory the kernel could touch.
            unsafe { ring.submission().push(&nop).expect("SQ full") };
        }
        ring.submit_and_wait(batch as usize).expect("enter");
        ring.completion().for_each(drop);
    }
    ns_per_op(start)
}

fn main() {
    let start = Instant::now();
    for _ in 0..N {
        // Safety: getppid takes no arguments and cannot fail.
        unsafe { libc::syscall(libc::SYS_getppid) };
    }
    println!("getppid() system call  {:5.0} ns", ns_per_op(start));
    let mut ring = IoUring::new(64).expect("io_uring_setup");
    println!("NOP, 1 per enter       {:5.0} ns", nops(&mut ring, 1));
    println!("NOP, 32 per enter      {:5.0} ns", nops(&mut ring, 32));
}
