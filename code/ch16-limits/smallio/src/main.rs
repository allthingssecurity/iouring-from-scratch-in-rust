//! Small I/O on one file, three ways: plain pread/pwrite, io_uring with one
//! SQE per io_uring_enter (queue depth 1), and io_uring with 32 SQEs per
//! enter. Prints nanoseconds per operation for each.
//! Usage: smallio read FILE OPS     4 KiB reads at random offsets
//!        smallio write FILE OPS    64-byte writes, one after the other
use io_uring::{opcode, types, IoUring};
use std::os::fd::AsRawFd;
use std::{env, fs, fs::File, fs::OpenOptions, time::Instant};

const BATCH: usize = 32;

struct Job {
    write: bool,
    size: usize,
    offsets: Vec<u64>,
}

fn offsets(write: bool, size: usize, ops: usize, file_len: u64) -> Vec<u64> {
    if write {
        return (0..ops as u64).map(|i| i * size as u64).collect();
    }
    let blocks = file_len / size as u64;
    let mut x: u64 = 0x9e37_79b9_7f4a_7c15; // xorshift: same offsets each run
    (0..ops).map(|_| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x % blocks) * size as u64
    }).collect()
}

fn plain(f: &File, job: &Job, bufs: &mut [Vec<u8>]) {
    let fd = f.as_raw_fd();
    for &off in &job.offsets {
        let b = bufs[0].as_mut_ptr() as *mut libc::c_void;
        // Safety: bufs[0] holds job.size bytes and outlives the call.
        let n = unsafe {
            if job.write {
                libc::pwrite(fd, b, job.size, off as i64)
            } else {
                libc::pread(fd, b, job.size, off as i64)
            }
        };
        assert_eq!(n, job.size as isize);
    }
}

/// Returns how many io-wq worker threads the ring has when it is done.
fn uring(f: &File, job: &Job, bufs: &mut [Vec<u8>], depth: usize) -> usize {
    let mut ring = IoUring::new(64).unwrap();
    let fd = types::Fd(f.as_raw_fd());
    for chunk in job.offsets.chunks(depth) {
        for (i, &off) in chunk.iter().enumerate() {
            let (p, len) = (bufs[i].as_mut_ptr(), job.size as u32);
            let sqe = if job.write {
                opcode::Write::new(fd, p, len).offset(off).build()
            } else {
                opcode::Read::new(fd, p, len).offset(off).build()
            };
            // Safety: bufs[i] stays alive and untouched until we have
            // reaped all of this chunk's CQEs below.
            unsafe { ring.submission().push(&sqe).unwrap() };
        }
        ring.submit_and_wait(chunk.len()).unwrap();
        for cqe in ring.completion() {
            assert_eq!(cqe.result(), job.size as i32);
        }
    }
    io_wq_threads()
}

fn io_wq_threads() -> usize {
    fs::read_dir("/proc/self/task").unwrap().filter(|t| {
        let p = t.as_ref().unwrap().path().join("comm");
        fs::read_to_string(p).unwrap_or_default().starts_with("iou-wrk")
    }).count()
}

fn main() {
    let a: Vec<String> = env::args().collect();
    let (mode, path, ops) = (a[1].as_str(), &a[2], a[3].parse().unwrap());
    let write = mode == "write";
    let size = if write { 64 } else { 4096 };
    let open = || OpenOptions::new().read(true).write(write).create(write)
        .truncate(write).open(path).unwrap();
    let len = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let job = Job { write, size, offsets: offsets(write, size, ops, len) };
    let mut bufs = vec![vec![b'x'; size]; BATCH];
    println!("{mode} {size} B x {ops} on {path}");
    let methods: [(&str, usize); 3] =
        [("plain", 0), ("io_uring QD1", 1), ("io_uring 32/enter", BATCH)];
    for (name, depth) in methods {
        let f = open(); // a write test starts from an empty file each time
        let t = Instant::now();
        let workers = if depth == 0 {
            plain(&f, &job, &mut bufs);
            0
        } else {
            uring(&f, &job, &mut bufs, depth)
        };
        let ns = t.elapsed().as_nanos() as f64 / ops as f64;
        println!("  {name:<18} {ns:>7.0} ns/op   io-wq threads: {workers}");
    }
}
