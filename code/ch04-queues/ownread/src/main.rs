//! kvring's situation in miniature: thousands of connections, a read
//! in flight on each, answers arriving in whatever order clients send.
//! With ownring every buffer comes back with its own result.
use ownring::{OwnRing, Ticket};
use std::collections::HashMap;
use std::io;
use std::os::fd::{AsFd, FromRawFd, OwnedFd, RawFd};

const CONNS: usize = 2000;

fn socketpair() -> (OwnedFd, OwnedFd) {
    let mut fds = [0 as RawFd; 2];
    // Safety: fds has room for two descriptors.
    let r = unsafe {
        libc::socketpair(libc::AF_UNIX, libc::SOCK_STREAM, 0,
            fds.as_mut_ptr())
    };
    assert_eq!(r, 0, "socketpair: {}", io::Error::last_os_error());
    // Safety: both fds are new and ours alone.
    unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) }
}

fn raise_fd_limit() {
    let mut l = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // Safety: l is a valid rlimit to fill and then pass back.
    unsafe {
        libc::getrlimit(libc::RLIMIT_NOFILE, &mut l);
        l.rlim_cur = l.rlim_max;
        libc::setrlimit(libc::RLIMIT_NOFILE, &l);
    }
}

fn main() -> io::Result<()> {
    raise_fd_limit();
    let conns: Vec<_> = (0..CONNS).map(|_| socketpair()).collect();
    let mut ring = OwnRing::new(256, 4096)?;
    let mut who: HashMap<Ticket, usize> = HashMap::new();
    for (i, (server, _client)) in conns.iter().enumerate() {
        let mut buf = Vec::with_capacity(64);
        loop {
            match ring.read(server.as_fd(), buf, 0) {
                Ok(t) => {
                    who.insert(t, i);
                    break;
                }
                Err(b) => {
                    // SQ full: hand what we have to the kernel, retry.
                    ring.submit(0)?;
                    buf = b;
                }
            }
        }
    }
    ring.submit(0)?;
    println!("{} reads in flight on {CONNS} connections", ring.in_flight());

    // Clients send in a scrambled order: 0, 997, 1994, 991, ...
    for k in 0..CONNS {
        let i = k * 997 % CONNS;
        let msg = format!("SET key:{i} {}", i * i);
        let fd = std::os::fd::AsRawFd::as_raw_fd(&conns[i].1);
        // Safety: msg is valid for msg.len() bytes.
        unsafe { libc::write(fd, msg.as_ptr().cast(), msg.len()) };
    }
    let (mut ok, mut first) = (0, Vec::new());
    for _ in 0..CONNS {
        let done = ring.wait()?;
        let i = who[&done.ticket];
        let want = format!("SET key:{i} {}", i * i);
        ok += (done.res? == want.len() && done.buf == want.as_bytes())
            as usize;
        if first.len() < 6 {
            first.push(i.to_string());
        }
    }
    println!("first completions came from connections {} ...",
        first.join(", "));
    println!("{ok} of {CONNS} buffers came back holding their own \
        connection's request");

    // Close a ring with reads still in flight: it cancels them and
    // waits for the kernel to let go of each buffer before freeing it.
    let mut ring = OwnRing::new(8, 16)?;
    for (server, _) in conns.iter().take(3) {
        let _forgotten = ring.read(server.as_fd(), vec![0; 64], 0);
    }
    ring.submit(0)?;
    println!("3 reads in flight, tickets dropped; in_flight {}",
        ring.in_flight());
    let n = ring.close();
    println!("close(): {n} cancelled and returned; in_flight {}",
        ring.in_flight());
    Ok(())
}
