//! Timeouts: a timeout that waits for a number of completions, and linked
//! timeouts as deadlines on a read, a connect and an fsync.
use cqeshow::reap;
use io_uring::{opcode, squeue::Entry, squeue::Flags, types, IoUring};
use std::{fs::File, io::Write, mem, net::Ipv4Addr, os::fd::AsRawFd};
use std::{thread, time::Duration, time::Instant};

fn run(ring: &mut IoUring, title: &str, sqes: &[Entry], names: &[&str]) {
    println!("== {title}");
    // Safety: the buffers, timespecs and addresses the SQEs point to live
    // in the caller's frame until reap() has seen every completion.
    unsafe { ring.submission().push_multiple(sqes).expect("SQ full") };
    reap(ring, sqes.len(), names, Instant::now());
}

fn ms(n: u32) -> types::Timespec {
    types::Timespec::new().nsec(n * 1_000_000)
}

fn pipe() -> (i32, i32) {
    let mut p = [0; 2];
    assert_eq!(unsafe { libc::pipe(p.as_mut_ptr()) }, 0);
    (p[0], p[1])
}

fn tcp_socket() -> i32 {
    unsafe { libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0) }
}

fn addr(ip: Ipv4Addr, port: u16) -> libc::sockaddr_in {
    let mut a: libc::sockaddr_in = unsafe { mem::zeroed() };
    a.sin_family = libc::AF_INET as u16;
    a.sin_port = port.to_be();
    a.sin_addr.s_addr = u32::from(ip).to_be();
    a
}

/// A connect with a 250 ms deadline: connect is linked to a LINK_TIMEOUT.
fn connect(ring: &mut IoUring, title: &str, to: libc::sockaddr_in) {
    let fd = types::Fd(tcp_socket());
    let len = mem::size_of::<libc::sockaddr_in>() as u32;
    let ts = ms(250);
    let ptr = &to as *const _ as *const libc::sockaddr;
    let sqes = [
        opcode::Connect::new(fd, ptr, len).build()
            .flags(Flags::IO_LINK).user_data(0),
        opcode::LinkTimeout::new(&ts).build().user_data(1),
    ];
    run(ring, title, &sqes, &["connect", "link timeout 250 ms"]);
    unsafe { libc::close(fd.0) };
}

fn main() -> std::io::Result<()> {
    let mut ring = IoUring::new(16)?;

    // A timeout with a count fires after that many other completions, or
    // when the time is up, whichever comes first.
    for count in [2, 3] {
        let ts = ms(1000);
        let sqes = [
            opcode::Timeout::new(&ts).count(count).build().user_data(0),
            opcode::Nop::new().build().user_data(1),
            opcode::Nop::new().build().user_data(2),
        ];
        let title = format!("timeout 1 s, count {count}, then 2 NOPs");
        run(&mut ring, &title, &sqes, &["timeout", "nop", "nop"]);
    }

    // A read from a pipe nobody writes to, with a 100 ms deadline.
    let (r, w) = pipe();
    let mut buf = [0u8; 64];
    let p = buf.as_mut_ptr();
    let ts = ms(100);
    let read = || {
        opcode::Read::new(types::Fd(r), p, 64)
            .build().flags(Flags::IO_LINK).user_data(0)
    };
    let names = ["read pipe", "link timeout 100 ms"];
    let sqes = [read(), opcode::LinkTimeout::new(&ts).build().user_data(1)];
    run(&mut ring, "read, nobody writes", &sqes, &names);

    // The same, but a thread writes after 20 ms: the deadline is cancelled.
    let writer = thread::spawn(move || {
        thread::sleep(Duration::from_millis(20));
        unsafe { libc::write(w, b"ping".as_ptr().cast(), 4) };
    });
    let sqes = [read(), opcode::LinkTimeout::new(&ts).build().user_data(1)];
    run(&mut ring, "read, a writer answers at 20 ms", &sqes, &names);
    writer.join().unwrap();

    // 192.0.2.1 is TEST-NET-1 (RFC 5737): nobody answers the SYN.
    connect(&mut ring, "connect to 192.0.2.1:80 (no answer)",
        addr(Ipv4Addr::new(192, 0, 2, 1), 80));
    connect(&mut ring, "connect to 127.0.0.1:1 (refused)",
        addr(Ipv4Addr::LOCALHOST, 1));

    // A deadline on an fsync that has 64 MiB of dirty pages to write.
    let path = "ch07-deadline.bin";
    let mut f = File::create(path)?;
    f.write_all(&vec![7u8; 64 << 20])?;
    let fd = types::Fd(f.as_raw_fd());
    let ts = ms(5);
    let sqes = [
        opcode::Fsync::new(fd).build().flags(Flags::IO_LINK).user_data(0),
        opcode::LinkTimeout::new(&ts).build().user_data(1),
    ];
    run(&mut ring, "fsync of 64 MiB, 5 ms deadline", &sqes,
        &["fsync", "link timeout 5 ms"]);

    // A deadline on a 32 MiB read of a file that is not in the page cache,
    // first as io_uring issues it, then sent straight to io-wq.
    drop(f);
    let f = File::open(path)?;
    let fd = types::Fd(f.as_raw_fd());
    let mut big = vec![0u8; 32 << 20];
    for (title, extra) in [
        ("cold read of 32 MiB, 5 ms deadline", Flags::empty()),
        ("the same with IOSQE_ASYNC", Flags::ASYNC),
    ] {
        unsafe { libc::posix_fadvise(fd.0, 0, 0, libc::POSIX_FADV_DONTNEED) };
        let sqes = [
            opcode::Read::new(fd, big.as_mut_ptr(), big.len() as u32)
                .offset(0).build().flags(Flags::IO_LINK | extra)
                .user_data(0),
            opcode::LinkTimeout::new(&ts).build().user_data(1),
        ];
        run(&mut ring, title, &sqes, &["read", "link timeout 5 ms"]);
    }
    std::fs::remove_file(path)
}
