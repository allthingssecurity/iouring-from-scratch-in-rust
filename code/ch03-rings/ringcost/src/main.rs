//! ns per operation: rawring against the io-uring crate, for NOPs and
//! 4 KiB reads from the page cache, with pread(2) as the yardstick.
//! The modes are interleaved over ROUNDS rounds, so a slow moment of
//! the VM hits all of them, and we print min, median and max.
use io_uring::{opcode, types, IoUring};
use rawring::*;
use std::os::fd::{AsRawFd, RawFd};
use std::time::Instant;
use std::{env, fs::File};

const N: u32 = 320_000;
const ROUNDS: usize = 7;

fn per_op(start: Instant) -> f64 {
    start.elapsed().as_nanos() as f64 / N as f64
}

fn pread(fd: RawFd, buf: &mut [u8]) -> f64 {
    let start = Instant::now();
    for _ in 0..N {
        // Safety: buf is valid for buf.len() bytes.
        let r = unsafe {
            libc::pread(fd, buf.as_mut_ptr().cast(), buf.len(), 0)
        };
        assert_eq!(r, buf.len() as isize);
    }
    per_op(start)
}

fn raw(ring: &mut Ring, batch: u32, fd: Option<RawFd>, buf: &mut [u8])
    -> f64 {
    let start = Instant::now();
    for _ in 0..N / batch {
        for _ in 0..batch {
            let sqe = ring.next_sqe().expect("SQ full");
            if let Some(fd) = fd {
                let len = buf.len() as u32;
                prep_rw(sqe, IORING_OP_READ, fd, buf.as_ptr(), len, 0, 1);
            }
        }
        // Safety: buf outlives every read; we reap them all below.
        unsafe { ring.submit_and_wait(batch) }.expect("enter");
        while let Some(cqe) = ring.reap() {
            assert!(cqe.res >= 0);
        }
    }
    per_op(start)
}

fn krate(ring: &mut IoUring, batch: u32, fd: Option<RawFd>,
    buf: &mut [u8]) -> f64 {
    let start = Instant::now();
    for _ in 0..N / batch {
        for _ in 0..batch {
            let e = match fd {
                Some(fd) => opcode::Read::new(types::Fd(fd),
                    buf.as_mut_ptr(), buf.len() as u32).build(),
                None => opcode::Nop::new().build(),
            };
            // Safety: buf outlives every read; we reap them all below.
            unsafe { ring.submission().push(&e).expect("SQ full") };
        }
        ring.submit_and_wait(batch as usize).expect("enter");
        for cqe in ring.completion() {
            assert!(cqe.result() >= 0);
        }
    }
    per_op(start)
}

fn main() {
    let path = env::args().nth(1).expect("usage: ringcost FILE");
    let file = File::open(path).expect("open");
    let fd = file.as_raw_fd();
    let mut buf = vec![0u8; 4096];
    let mut r = Ring::new(64).expect("rawring");
    let mut k = IoUring::new(64).expect("io-uring");
    let names = ["pread 4 KiB", "rawring NOP x1", "io-uring NOP x1",
        "rawring NOP x32", "io-uring NOP x32", "rawring read x1",
        "io-uring read x1"];
    let mut res = vec![Vec::new(); names.len()];
    for _ in 0..ROUNDS {
        let b = &mut buf;
        res[0].push(pread(fd, b));
        res[1].push(raw(&mut r, 1, None, b));
        res[2].push(krate(&mut k, 1, None, b));
        res[3].push(raw(&mut r, 32, None, b));
        res[4].push(krate(&mut k, 32, None, b));
        res[5].push(raw(&mut r, 1, Some(fd), b));
        res[6].push(krate(&mut k, 1, Some(fd), b));
    }
    println!("{:<18} {:>7} {:>7} {:>7}  (ns/op, {ROUNDS} rounds)",
        "mode", "min", "median", "max");
    for (name, v) in names.iter().zip(res.iter_mut()) {
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!("{:<18} {:>7.0} {:>7.0} {:>7.0}", name, v[0],
            v[ROUNDS / 2], v[ROUNDS - 1]);
    }
}
