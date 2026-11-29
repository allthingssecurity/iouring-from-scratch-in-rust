//! Submit one kind of request and report where the kernel ran it: how many
//! CQEs were already there when io_uring_enter returned (inline), how long
//! the rest took, and which threads the process has afterwards.
//! Usage: whereruns CASE [DIR]     (DIR holds the test files, /var/tmp)
//!   cached    16 reads of 4 KiB from a file in the page cache
//!   cold      the same reads after dropping the file's cached pages
//!   direct    the same reads with O_DIRECT (to the disk, no page cache)
//!   async     cached reads with IOSQE_ASYNC set
//!   write     16 buffered writes of 64 KiB to a file in DIR
//!   fsync     one fsync of a file with dirty pages
//!   pipe      a read from an empty pipe; then we write to the pipe
//!   socket    a recv on a quiet TCP socket; then the peer sends
//!   sockasync the same recv with IOSQE_ASYNC set
use io_uring::{opcode, squeue, types, IoUring};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::net::{TcpListener, TcpStream};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::time::Instant;

const N: usize = 16;
const BUF: usize = 64 * 1024;
const MIB: u64 = 1 << 20;

fn data_file(dir: &str) -> io::Result<String> {
    let path = format!("{dir}/ch05-data");
    if fs::metadata(&path).map(|m| m.len()).unwrap_or(0) != 16 * MIB {
        let mut f = File::create(&path)?;
        f.write_all(&vec![7u8; 16 * MIB as usize])?;
        f.sync_all()?;
    }
    Ok(path)
}

/// Thread names in this process, with counts: "1 x whereruns, ...".
fn threads() -> String {
    let mut names = BTreeMap::new();
    for t in fs::read_dir("/proc/self/task").unwrap() {
        let p = t.unwrap().path().join("comm");
        let n = fs::read_to_string(p).unwrap_or_default();
        *names.entry(n.trim().to_string()).or_insert(0) += 1;
    }
    let v: Vec<_> = names.iter().map(|(n, c)| format!("{c} x {n}")).collect();
    v.join(", ")
}

fn reads(fd: RawFd, base: *mut u8, flags: squeue::Flags) -> Vec<squeue::Entry> {
    (0..N)
        .map(|i| {
            // One read per MiB, so readahead of one cannot serve the next.
            let buf = unsafe { base.add(i * BUF) };
            opcode::Read::new(types::Fd(fd), buf, 4096)
                .offset(i as u64 * MIB)
                .build()
                .flags(flags)
                .user_data(i as u64)
        })
        .collect()
}

fn main() -> io::Result<()> {
    let case = std::env::args().nth(1).unwrap_or_default();
    let dir = std::env::args().nth(2).unwrap_or("/var/tmp".into());
    let mut ring = IoUring::new(64)?;
    // One aligned slab for all buffers: O_DIRECT needs 4 KiB alignment.
    let mut mem = vec![0u8; N * BUF + 4096];
    let off = mem.as_ptr().align_offset(4096);
    let base = mem[off..].as_mut_ptr();
    let none = squeue::Flags::empty();
    let mut keep: Vec<File> = Vec::new(); // files must outlive the SQEs
    let (mut pipe, mut peer) = ([-1; 2], None::<TcpStream>);
    let sqes: Vec<squeue::Entry> = match case.as_str() {
        "cached" | "async" | "cold" => {
            let path = data_file(&dir)?;
            fs::read(&path)?; // now every page is cached
            let f = File::open(&path)?;
            if case == "cold" {
                // Safety: plain syscalls on a file we own.
                unsafe {
                    libc::posix_fadvise(f.as_raw_fd(), 0, 0, 4); // DONTNEED
                    libc::posix_fadvise(f.as_raw_fd(), 0, 0, 1); // RANDOM
                }
            }
            let fl = if case == "async" { squeue::Flags::ASYNC } else { none };
            let v = reads(f.as_raw_fd(), base, fl);
            keep.push(f);
            v
        }
        "direct" => {
            let f = OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_DIRECT)
                .open(data_file(&dir)?)?;
            let v = reads(f.as_raw_fd(), base, none);
            keep.push(f);
            v
        }
        "write" => {
            let f = File::create(format!("{dir}/ch05-wfile"))?;
            let fd = types::Fd(f.as_raw_fd());
            let v = (0..N)
                .map(|i| {
                    let buf = unsafe { base.add(i * BUF) };
                    opcode::Write::new(fd, buf, BUF as u32)
                        .offset((i * BUF) as u64)
                        .build()
                        .user_data(i as u64)
                })
                .collect();
            keep.push(f);
            v
        }
        "fsync" => {
            let mut f = File::create(format!("{dir}/ch05-sfile"))?;
            f.write_all(&vec![1u8; BUF])?; // dirty pages for fsync to write
            let e = opcode::Fsync::new(types::Fd(f.as_raw_fd())).build();
            keep.push(f);
            vec![e]
        }
        "pipe" => {
            // Safety: pipe() fills the two-element array we pass.
            unsafe { libc::pipe(pipe.as_mut_ptr()) };
            vec![opcode::Read::new(types::Fd(pipe[0]), base, 4096).build()]
        }
        "socket" | "sockasync" => {
            let l = TcpListener::bind("127.0.0.1:0")?;
            let c = TcpStream::connect(l.local_addr()?)?;
            let (s, _) = l.accept()?;
            let asy = case == "sockasync";
            let fl = if asy { squeue::Flags::ASYNC } else { none };
            let e = opcode::Recv::new(types::Fd(s.as_raw_fd()), base, 4096)
                .build()
                .flags(fl);
            peer = Some(c);
            keep.push(File::from(std::os::fd::OwnedFd::from(s)));
            vec![e]
        }
        _ => {
            eprintln!("usage: whereruns CASE [DIR] (see the source)");
            std::process::exit(2);
        }
    };
    let t0 = Instant::now();
    // Safety: the buffers (mem), files (keep) and pipe outlive the SQEs;
    // we wait for every completion before returning.
    unsafe { ring.submission().push_multiple(&sqes).expect("SQ full") };
    ring.submit()?; // to_submit = n, min_complete = 0: never waits
    let inline = ring.completion().len();
    let t_inline = t0.elapsed();
    if pipe[1] >= 0 || peer.is_some() {
        // Give the request time to block, if it were going to.
        std::thread::sleep(std::time::Duration::from_millis(5));
        println!("after 5 ms: {}", threads());
    }
    if pipe[1] >= 0 {
        // Safety: writing a static buffer to our own pipe.
        unsafe { libc::write(pipe[1], b"hello\n".as_ptr().cast(), 6) };
    }
    if let Some(c) = peer.as_mut() {
        c.write_all(b"ping")?;
    }
    ring.submit_and_wait(sqes.len())?;
    let t_all = t0.elapsed();
    let mut res = BTreeMap::new();
    for cqe in ring.completion() {
        *res.entry(cqe.result()).or_insert(0) += 1;
    }
    println!(
        "{case}: {} SQEs, {inline} CQEs ready when submit returned ({:?}), \
         all done after {:?}",
        sqes.len(),
        t_inline,
        t_all
    );
    println!("results (value x count): {res:?}");
    println!("threads now: {}", threads());
    drop(keep);
    Ok(())
}
