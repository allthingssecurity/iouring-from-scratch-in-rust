//! The simplest io_uring kvring there is: one thread, one ring, one
//! ACCEPT, then RECV, run the commands, SEND the replies, RECV again. No
//! multishot, no buffer rings, no registered files (chapter 10 adds those).
//! Chapter 16 runs it against kvring-threads with one to four clients.
//! At start it probes for io_uring and the three opcodes it needs; if any
//! is missing it says why and serves with one thread per client instead.
//! Usage: kvring-uring-basic [ADDR] [--threads]   (default 127.0.0.1:6400)
use io_uring::{opcode, squeue, types, IoUring, Probe};
use kvcore::{parse, Store};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::fd::{AsRawFd, IntoRawFd};
use std::sync::Arc;

const ACCEPT: u64 = u64::MAX; // user_data for the accept; others = slot
const SEND_BIT: u64 = 1 << 32; // set on a connection's SEND

struct Conn {
    fd: i32,
    buf: Vec<u8>,
    have: usize, // bytes in buf not yet parsed
    out: Vec<u8>,
    sent: usize, // bytes of out the kernel has taken so far
}

fn push(ring: &mut IoUring, sqe: squeue::Entry) {
    // Safety: every SQE points into a Conn's buf or out, which is not
    // touched or freed until that SQE's CQE has come back (one operation
    // per connection at a time).
    unsafe { ring.submission().push(&sqe).expect("SQ full") };
}

fn recv(ring: &mut IoUring, c: &mut Conn, slot: usize) {
    if c.have == c.buf.len() {
        c.buf.resize(c.buf.len() * 2, 0); // safe: no RECV in flight now
    }
    let spare = &mut c.buf[c.have..];
    let op = opcode::Recv::new(types::Fd(c.fd), spare.as_mut_ptr(),
                               spare.len() as u32);
    push(ring, op.build().user_data(slot as u64));
}

fn send(ring: &mut IoUring, c: &mut Conn, slot: usize) {
    let rest = &c.out[c.sent..];
    let op = opcode::Send::new(types::Fd(c.fd), rest.as_ptr(),
                               rest.len() as u32);
    push(ring, op.build().user_data(slot as u64 | SEND_BIT));
}

/// Can we use io_uring here? Ok(ring), or the reason we can't, in words
/// an operator can act on.
fn probe() -> Result<IoUring, String> {
    let ring = IoUring::new(256).map_err(|e| match e.raw_os_error() {
        Some(libc::EPERM) => format!("{e}: kernel.io_uring_disabled, \
            or a seccomp profile that answers EPERM (Docker)"),
        Some(libc::ENOSYS) => format!("{e}: kernel without io_uring, \
            or a seccomp profile that answers ENOSYS (Podman)"),
        Some(libc::ENOMEM) => format!("{e}: RLIMIT_MEMLOCK too low?"),
        _ => e.to_string(),
    })?;
    let mut p = Probe::new();
    ring.submitter().register_probe(&mut p).map_err(|e| e.to_string())?;
    let need = [("ACCEPT", opcode::Accept::CODE), ("RECV", opcode::Recv::CODE),
                ("SEND", opcode::Send::CODE)];
    for (name, code) in need {
        if !p.is_supported(code) {
            return Err(format!("kernel lacks IORING_OP_{name}"));
        }
    }
    Ok(ring)
}

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let addr = args.iter().find(|a| !a.starts_with("--")).cloned()
        .unwrap_or("127.0.0.1:6400".into());
    let listener = TcpListener::bind(&addr)?;
    let ring = if args.iter().any(|a| a == "--threads") {
        Err("--threads given".to_string())
    } else {
        probe()
    };
    match ring {
        Ok(ring) => {
            eprintln!("kvring-uring-basic on {addr}: io_uring");
            serve_ring(listener, ring)
        }
        Err(why) => {
            eprintln!("kvring-uring-basic on {addr}: io_uring not used \
                       ({why}); one thread per client instead");
            serve_threads(listener)
        }
    }
}

/// The fallback: kvring-threads' loop, blocking read and write.
fn serve_threads(listener: TcpListener) -> std::io::Result<()> {
    let store = Arc::new(Store::default());
    for sock in listener.incoming() {
        let (mut sock, store) = (sock?, store.clone());
        std::thread::spawn(move || -> std::io::Result<()> {
            sock.set_nodelay(true)?;
            let (mut buf, mut have, mut out) = (vec![0; 16384], 0, Vec::new());
            loop {
                if have == buf.len() {
                    buf.resize(buf.len() * 2, 0);
                }
                let n = sock.read(&mut buf[have..])?;
                if n == 0 {
                    return Ok(());
                }
                have += n;
                let mut used = 0;
                while let Ok(Some((cmd, len))) = parse(&buf[used..have]) {
                    store.execute(&cmd, &mut out);
                    used += len;
                }
                buf.copy_within(used..have, 0);
                have -= used;
                sock.write_all(&out)?;
                out.clear();
            }
        });
    }
    Ok(())
}

fn serve_ring(listener: TcpListener, mut ring: IoUring)
    -> std::io::Result<()> {
    let lfd = types::Fd(listener.as_raw_fd());
    let store = Store::default();
    let mut conns: Vec<Option<Conn>> = Vec::new();
    let accept = || opcode::Accept::new(lfd, std::ptr::null_mut(),
                                        std::ptr::null_mut())
        .build().user_data(ACCEPT);
    push(&mut ring, accept());
    loop {
        ring.submit_and_wait(1)?;
        let cqes: Vec<(u64, i32)> =
            ring.completion().map(|c| (c.user_data(), c.result())).collect();
        for (ud, res) in cqes {
            if ud == ACCEPT {
                push(&mut ring, accept());
                if res < 0 {
                    continue;
                }
                let s = TcpStream::from(unsafe_fd(res));
                s.set_nodelay(true)?;
                let slot = conns.iter().position(|c| c.is_none())
                    .unwrap_or_else(|| { conns.push(None); conns.len() - 1 });
                conns[slot] = Some(Conn { fd: s.into_raw_fd(),
                    buf: vec![0; 16 * 1024], have: 0, out: Vec::new(),
                    sent: 0 });
                recv(&mut ring, conns[slot].as_mut().unwrap(), slot);
                continue;
            }
            let slot = (ud & 0xffff_ffff) as usize;
            let c = conns[slot].as_mut().unwrap();
            if res <= 0 {
                // Safety: peer closed or an error. No operation of ours
                // is in flight for this connection, so fd and buffers go.
                unsafe { libc::close(c.fd) };
                conns[slot] = None;
                continue;
            }
            if ud & SEND_BIT != 0 {
                c.sent += res as usize;
                if c.sent < c.out.len() {
                    send(&mut ring, c, slot); // short send: the rest
                } else {
                    c.out.clear();
                    c.sent = 0;
                    recv(&mut ring, c, slot);
                }
                continue;
            }
            c.have += res as usize;
            let mut used = 0;
            // A protocol error just stops parsing here; a real server
            // would answer -ERR and close, as kvring-threads does.
            while let Ok(Some((cmd, len))) = parse(&c.buf[used..c.have]) {
                store.execute(&cmd, &mut c.out);
                used += len;
            }
            c.buf.copy_within(used..c.have, 0);
            c.have -= used;
            if c.out.is_empty() {
                recv(&mut ring, c, slot); // half a command so far
            } else {
                send(&mut ring, c, slot);
            }
        }
    }
}

fn unsafe_fd(fd: i32) -> std::os::fd::OwnedFd {
    use std::os::fd::FromRawFd;
    // Safety: fd is a socket the kernel just created for us in ACCEPT.
    unsafe { std::os::fd::OwnedFd::from_raw_fd(fd) }
}
