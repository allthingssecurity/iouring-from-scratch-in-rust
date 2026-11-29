//! What one operation costs, in ns, for each way of driving a ring.
//! Usage: opcost WORK SETUP BATCH [OPS]
//!   WORK   nop | read (4 KiB from the page cache) | echo (64 B over
//!          loopback TCP: client send, server recv, server send, client
//!          recv; one op each) | armed (echo with each recv submitted
//!          before its send, so it waits on a poll)
//!   SETUP  syscall (no ring: getppid, pread, send/recv) | ring | files |
//!          regring | coop | single | defer: each adds to the one before;
//!          bufs = files + registered buffers; sqpoll = files + SQPOLL
//!   BATCH  SQEs per io_uring_enter (echo: socket pairs per round)
//! Prints wall-clock and CPU time per op (CPU counts every thread of the
//! process, the SQPOLL thread included) and io_uring_enter calls per op.
//! Env: SQCPU=n pins the SQPOLL thread (default 0); SQWAIT=1 makes the
//! sqpoll setup wait for CQEs in io_uring_enter instead of spinning.
use io_uring::{opcode, squeue::Entry, types, IoUring};
use std::fs::{self, File};
use std::net::{TcpListener, TcpStream};
use std::os::fd::{AsRawFd, RawFd};
use std::time::Instant;

const LADDER: [&str; 6] = ["ring", "files", "regring", "coop", "single",
                           "defer"];

/// Does SETUP include STEP?
fn has(setup: &str, step: &str) -> bool {
    let at = |s| LADDER.iter().position(|x| *x == s);
    match (setup, step) {
        ("bufs" | "sqpoll", "ring" | "files") => true,
        ("bufs", "bufs") => true,
        _ => matches!((at(setup), at(step)), (Some(s), Some(i)) if i <= s),
    }
}

fn cpu_ns() -> f64 {
    // Safety: getrusage fills the struct we pass.
    let mut ru: libc::rusage = unsafe { std::mem::zeroed() };
    unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut ru) };
    let t = |v: libc::timeval| v.tv_sec as f64 * 1e9 + v.tv_usec as f64 * 1e3;
    t(ru.ru_utime) + t(ru.ru_stime)
}

/// The fds an op works on, and the bytes it moves.
struct Work {
    fds: Vec<RawFd>,
    /// (index into fds, is a read/recv) for each SQE of one round
    ops: Vec<(usize, bool)>,
    len: u32,
}

fn work(kind: &str, batch: usize, keep: &mut Vec<File>) -> Work {
    match kind {
        "nop" => Work { fds: vec![], ops: vec![(0, false); batch], len: 0 },
        "read" => {
            let path = "/var/tmp/ch06-data";
            if fs::metadata(path).map_or(true, |m| m.len() != 1 << 20) {
                fs::write(path, vec![1u8; 1 << 20]).unwrap();
            }
            fs::read(path).unwrap(); // now every page is cached
            let f = File::open(path).unwrap();
            let ops = vec![(0, true); batch];
            let w = Work { fds: vec![f.as_raw_fd()], ops, len: 4096 };
            keep.push(f);
            w
        }
        _ => {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let (mut fds, mut ops) = (vec![], vec![]);
            for _ in 0..batch {
                let c = TcpStream::connect(l.local_addr().unwrap()).unwrap();
                let s = l.accept().unwrap().0;
                c.set_nodelay(true).unwrap();
                s.set_nodelay(true).unwrap();
                fds.push(c.as_raw_fd());
                fds.push(s.as_raw_fd());
                keep.push(File::from(std::os::fd::OwnedFd::from(c)));
                keep.push(File::from(std::os::fd::OwnedFd::from(s)));
            }
            let (c, s) = (|p: usize| 2 * p, |p: usize| 2 * p + 1); // fd index
            let order: [(fn(usize) -> usize, bool); 4] = if kind == "echo" {
                // Each recv finds its data already queued: inline.
                [(c, false), (s, true), (s, false), (c, true)]
            } else {
                // armed: each recv goes first, parks on a poll, and the
                // send that follows wakes it through task_work.
                [(s, true), (c, false), (c, true), (s, false)]
            };
            for (fd, rd) in order {
                for p in 0..batch { ops.push((fd(p), rd)); }
            }
            Work { fds, ops, len: 64 }
        }
    }
}

/// CPU time of the SQPOLL thread (iou-sqp-*), in ns; 0 if there is none.
fn sqpoll_cpu_ns() -> f64 {
    for t in fs::read_dir("/proc/self/task").unwrap().flatten() {
        let comm = fs::read_to_string(t.path().join("comm")).unwrap();
        if comm.starts_with("iou-sqp") {
            let st = fs::read_to_string(t.path().join("stat")).unwrap();
            let f: Vec<&str> = st.rsplit(") ").next().unwrap().split(' ')
                .collect(); // fields from 3 (state) on
            let ticks: f64 = f[11].parse::<f64>().unwrap()
                + f[12].parse::<f64>().unwrap(); // utime + stime
            return ticks * 1e9 / 100.0; // USER_HZ is 100
        }
    }
    0.0
}

fn main() -> std::io::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 4 {
        eprintln!("usage: opcost nop|read|echo SETUP BATCH [OPS]");
        std::process::exit(2);
    }
    let (kind, setup) = (a[1].as_str(), a[2].as_str());
    let batch: usize = a[3].parse().unwrap();
    let mut keep = Vec::new();
    let w = work(kind, batch, &mut keep);
    let per_round = w.ops.len();
    let dflt = match (kind, batch) {
        ("echo" | "armed", 1) => 400_000,
        ("echo" | "armed", _) => 1_000_000,
        ("read", 32) => 4_000_000,
        (_, 1) => 1_000_000,
        _ => 8_000_000,
    };
    let total: usize = a.get(4).map_or(dflt, |v| v.parse().unwrap());
    let rounds = total / per_round;
    let warm = rounds / 10;
    let mut slab = vec![0u8; per_round * 4096];
    let expect = w.len as i32;
    let (mut t0, mut c0, mut s0, mut enters) = (Instant::now(), 0.0, 0.0, 0);

    if setup == "syscall" && kind == "armed" {
        eprintln!("armed needs a ring: a blocking recv would wait forever");
        std::process::exit(2);
    }
    if setup == "syscall" {
        for r in 0..warm + rounds {
            if r == warm {
                (t0, c0) = (Instant::now(), cpu_ns());
            }
            for (k, &(fd, rd)) in w.ops.iter().enumerate() {
                let p = slab[k * 4096..].as_mut_ptr().cast();
                // Safety: p points into slab, which holds 4096 bytes per op.
                let n = unsafe {
                    match (kind, rd) {
                        ("nop", _) => {
                            libc::getppid();
                            0
                        }
                        ("read", _) => libc::pread(w.fds[0], p, 4096,
                                                   (k % 256) as i64 * 4096),
                        (_, true) => libc::recv(w.fds[fd], p, 64, 0),
                        _ => libc::send(w.fds[fd], p, 64, 0),
                    }
                };
                assert_eq!(n, expect as isize, "op {k}");
            }
        }
        enters = rounds * per_round;
    } else {
        let mut b = IoUring::<Entry>::builder();
        if has(setup, "coop") {
            b.setup_coop_taskrun().setup_taskrun_flag();
        }
        if has(setup, "single") {
            b.setup_single_issuer();
        }
        if has(setup, "defer") {
            b.setup_defer_taskrun();
        }
        if setup == "sqpoll" {
            let cpu = std::env::var("SQCPU").map_or(0, |v| v.parse().unwrap());
            b.setup_sqpoll(1000).setup_sqpoll_cpu(cpu);
        }
        let mut ring = b.build(256)?;
        let files = has(setup, "files") && kind != "nop";
        let bufs = has(setup, "bufs") && kind == "read";
        if files {
            ring.submitter().register_files(&w.fds)?;
        }
        if bufs {
            let iov = libc::iovec {
                iov_base: slab.as_mut_ptr().cast(),
                iov_len: slab.len(),
            };
            // Safety: slab outlives the ring (dropped after it, below).
            unsafe { ring.submitter().register_buffers(&[iov])? };
        }
        let mut sqes = Vec::new();
        for (k, &(i, rd)) in w.ops.iter().enumerate() {
            let p = slab[k * 4096..].as_mut_ptr();
            let off = (k % 256) as u64 * 4096;
            macro_rules! sqe {
                ($fd:expr) => {
                    match (kind, rd) {
                        ("nop", _) => opcode::Nop::new().build(),
                        ("read", _) if bufs => {
                            opcode::ReadFixed::new($fd, p, 4096, 0)
                                .offset(off)
                                .build()
                        }
                        ("read", _) => {
                            opcode::Read::new($fd, p, 4096).offset(off).build()
                        }
                        (_, true) => opcode::Recv::new($fd, p, 64).build(),
                        _ => opcode::Send::new($fd, p, 64).build(),
                    }
                };
            }
            let e = if files {
                sqe!(types::Fixed(i as u32))
            } else {
                sqe!(types::Fd(w.fds.get(i).copied().unwrap_or(-1)))
            };
            sqes.push(e.user_data(k as u64));
        }
        let sqpoll = setup == "sqpoll";
        // SQWAIT: wait for CQEs in io_uring_enter instead of spinning.
        let sqwait = std::env::var_os("SQWAIT").is_some();
        let lost = std::env::var_os("REGRING_LOST").is_some();
        if has(setup, "regring") && lost {
            // The mistake: ring.submitter() makes a new Submitter each time,
            // and the registered index lives in that temporary one.
            ring.submitter().register_ring_fd()?;
        }
        let (mut sub, mut sq, mut cq) = ring.split();
        if has(setup, "regring") && !lost {
            sub.register_ring_fd()?; // this Submitter does all our enters
        }
        for r in 0..warm + rounds {
            if r == warm {
                (t0, c0, s0, enters) =
                    (Instant::now(), cpu_ns(), sqpoll_cpu_ns(), 0);
            }
            for (ci, chunk) in sqes.chunks(batch).enumerate() {
                // Safety: the buffers in slab and the fds in keep outlive
                // the ring; we reap every CQE before reusing a buffer.
                unsafe { sq.push_multiple(chunk).expect("SQ full") };
                sq.sync();
                // armed: the recvs cannot finish before their sends are
                // in, so we submit without waiting and wait once per round.
                let last = ci + 1 == per_round.div_ceil(batch);
                let want = match (kind, last) {
                    ("armed", true) => per_round,
                    ("armed", false) => 0,
                    _ => chunk.len(),
                };
                if sqpoll {
                    // The thread picks the SQEs up by itself unless it
                    // went to sleep; then one enter wakes it.
                    if sq.need_wakeup() {
                        sub.submit()?;
                        enters += 1;
                    }
                    loop {
                        cq.sync();
                        if cq.len() >= want { break; }
                        if sqwait {
                            sub.submit_and_wait(want)?;
                            enters += 1;
                        } else {
                            std::hint::spin_loop();
                        }
                    }
                } else {
                    sub.submit_and_wait(want)?;
                    enters += 1;
                    cq.sync();
                }
                if want == 0 {
                    continue;
                }
                for cqe in &mut cq {
                    assert_eq!(cqe.result(), expect, "op {}", cqe.user_data());
                }
                cq.sync();
            }
        }
    }
    let ops = (rounds * per_round) as f64;
    let wall = t0.elapsed().as_nanos() as f64 / ops;
    let cpu = (cpu_ns() - c0) / ops;
    let sqp = (sqpoll_cpu_ns() - s0) / ops;
    println!(
        "{kind:<4} {setup:<7} batch {batch:>2}: {wall:7.1} ns/op wall, \
         {cpu:7.1} ns/op CPU (SQPOLL thread {sqp:.1}), {:.3} enters/op",
        enters as f64 / ops
    );
    drop(keep);
    Ok(())
}
