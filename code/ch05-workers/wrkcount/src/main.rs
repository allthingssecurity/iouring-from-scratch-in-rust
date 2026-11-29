//! Put OPS file requests in flight at once and count the io-wq worker
//! threads (iou-wrk-*) the kernel starts for them, with an optional limit.
//! Usage: wrkcount OP OPS FILES SIZE DIR [MAX_BOUNDED [MAX_UNBOUNDED]]
//!   OP write: buffered writes of SIZE bytes, spread over FILES files
//!   OP fsync: each file gets SIZE dirty bytes first (not timed), then
//!             one fsync per file (OPS is then FILES)
//!   OP aread: OPS reads of SIZE bytes with IOSQE_ASYNC, 64 KiB apart,
//!             from a file whose pages we dropped first (a cold cache)
//!   OP recv:  OPS recvs with IOSQE_ASYNC on quiet loopback TCP sockets;
//!             after 100 ms the peers send (FILES, SIZE, DIR unused)
use io_uring::{opcode, types, IoUring};
use std::fs::{self, File};
use std::io::{self, Write};
use std::net::{TcpListener, TcpStream};
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Watch /proc/self/task every millisecond while `stop` is false; return
/// (most io-wq workers alive at once, distinct workers seen).
fn sample(stop: Arc<AtomicBool>) -> (usize, usize) {
    let (mut peak, mut seen) = (0, std::collections::HashSet::new());
    while !stop.load(Relaxed) {
        let mut now = 0;
        for t in fs::read_dir("/proc/self/task").unwrap().flatten() {
            let comm = fs::read_to_string(t.path().join("comm"));
            if comm.unwrap_or_default().starts_with("iou-wrk") {
                now += 1;
                seen.insert(t.file_name());
            }
        }
        peak = peak.max(now);
        std::thread::sleep(Duration::from_millis(1));
    }
    (peak, seen.len())
}

fn main() -> io::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 6 {
        eprintln!("usage: wrkcount OP OPS FILES SIZE DIR [BOUND [UNBOUND]]");
        std::process::exit(2);
    }
    let (op, files) = (a[1].as_str(), a[3].parse::<usize>().unwrap());
    let size: usize = a[4].parse().unwrap();
    let ops = if op == "fsync" { files } else { a[2].parse().unwrap() };
    let dir = format!("{}/ch05w", a[5]);
    fs::create_dir_all(&dir)?;
    let mut ring = IoUring::new(256)?;
    let mut lim = [0u32; 2]; // [bounded, unbounded]; 0 = leave as is
    ring.submitter().register_iowq_max_workers(&mut lim)?;
    let mut note = String::new();
    if a.len() > 6 {
        let arg = |i: usize| a.get(i).map_or(0, |v| v.parse().unwrap());
        let mut set = [arg(6), arg(7)];
        note = format!(" (set to {}, {}; 0 = unchanged)", set[0], set[1]);
        ring.submitter().register_iowq_max_workers(&mut set)?;
    }
    let mut fv = Vec::new();
    for i in 0..files {
        let mut f = File::create(format!("{dir}/f{i:03}"))?;
        if op == "fsync" {
            f.write_all(&vec![1u8; size])?;
        }
        fv.push(f);
    }
    let mut data = None; // the cold file for OP aread
    if op == "aread" {
        let path = format!("{dir}/data");
        let len = (ops * 65536) as u64;
        if fs::metadata(&path).map_or(true, |m| m.len() != len) {
            fs::write(&path, vec![3u8; len as usize])?;
            File::open(&path)?.sync_all()?;
        }
        let f = File::open(&path)?;
        // Safety: plain syscalls on our own fd. DONTNEED drops the cached
        // pages (they are clean), RANDOM turns read-ahead off.
        unsafe {
            libc::posix_fadvise(f.as_raw_fd(), 0, 0, libc::POSIX_FADV_DONTNEED);
            libc::posix_fadvise(f.as_raw_fd(), 0, 0, libc::POSIX_FADV_RANDOM);
        }
        data = Some(f);
    }
    let buf = vec![2u8; size.max(64) * ops];
    let mut socks = Vec::new(); // (client, server) pairs for OP recv
    if op == "recv" {
        let l = TcpListener::bind("127.0.0.1:0")?;
        for _ in 0..ops {
            let c = TcpStream::connect(l.local_addr()?)?;
            socks.push((c, l.accept()?.0));
        }
    }
    let stop = Arc::new(AtomicBool::new(false));
    let s2 = stop.clone();
    let sampler = std::thread::spawn(move || sample(s2));
    let t0 = Instant::now();
    for i in 0..ops {
        let e = match op {
            "recv" => {
                let fd = types::Fd(socks[i].1.as_raw_fd());
                opcode::Recv::new(fd, buf.as_ptr() as *mut u8, 64)
                    .build()
                    .flags(io_uring::squeue::Flags::ASYNC)
            }
            "aread" => {
                let fd = types::Fd(data.as_ref().unwrap().as_raw_fd());
                let p = buf[i * size..].as_ptr() as *mut u8;
                opcode::Read::new(fd, p, size as u32)
                    .offset(i as u64 * 65536)
                    .build()
                    .flags(io_uring::squeue::Flags::ASYNC)
            }
            "fsync" => opcode::Fsync::new(types::Fd(fv[i].as_raw_fd())).build(),
            _ => {
                let fd = types::Fd(fv[i % files].as_raw_fd());
                let off = (i / files * size) as u64;
                opcode::Write::new(fd, buf.as_ptr(), size as u32)
                    .offset(off)
                    .build()
            }
        };
        // Safety: buf, the files and the sockets live until every CQE is
        // reaped below. (All recvs share buf: we only count bytes.)
        unsafe { ring.submission().push(&e.user_data(i as u64)).unwrap() };
    }
    ring.submit()?;
    if op == "recv" {
        std::thread::sleep(Duration::from_millis(100));
        for (c, _) in socks.iter_mut() {
            c.write_all(b"x")?;
        }
    }
    ring.submit_and_wait(ops)?;
    let ms = t0.elapsed().as_secs_f64() * 1e3;
    let bad = ring.completion().filter(|c| c.result() < 0).count();
    stop.store(true, Relaxed);
    let (peak, seen) = sampler.join().unwrap();
    println!(
        "{op} x{ops} over {files} files, {size} B each; io-wq limits \
         bounded {}, unbounded {}{note}",
        lim[0], lim[1]
    );
    println!(
        "  {ms:.1} ms, errors {bad}, iou-wrk threads: peak {peak}, \
         distinct {seen}"
    );
    Ok(())
}
