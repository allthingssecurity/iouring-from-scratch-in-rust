//! kvring on epoll (through mio): one event loop per thread, each with its
//! own listening socket on the same port. The fair comparison for the
//! io_uring version: same threads, same store, same parser.
//! Usage: kvring-epoll [ADDR] [-t THREADS]   (default 0.0.0.0:6396, 2)
use kvcore::Store;
use mio::net::{TcpListener, TcpStream};
use mio::{Events, Interest, Poll, Token};
use std::io::{ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::sync::Arc;

const LISTENER: Token = Token(usize::MAX);

struct Conn {
    sock: TcpStream,
    pending: Vec<u8>, // the start of a command that was cut in half
    out: Vec<u8>,     // replies the socket would not take yet
}

fn main() -> std::io::Result<()> {
    let addr = kvnet::addr("0.0.0.0:6396");
    let threads: usize = kvnet::opt("-t").map_or(2, |t| t.parse().unwrap());
    let store = Arc::new(Store::default());
    eprintln!("kvring-epoll listening on {addr}, {threads} threads");
    let workers: Vec<_> = (0..threads)
        .map(|_| {
            let (addr, store) = (addr.clone(), store.clone());
            std::thread::spawn(move || event_loop(&addr, &store))
        })
        .collect();
    for w in workers {
        w.join().unwrap()?;
    }
    Ok(())
}

fn event_loop(addr: &str, store: &Store) -> std::io::Result<()> {
    let std_l = kvnet::listener(addr, 4096)?;
    std_l.set_nonblocking(true)?;
    let mut listener = TcpListener::from_std(std_l);
    let mut poll = Poll::new()?;
    poll.registry()
        .register(&mut listener, LISTENER, Interest::READABLE)?;
    let mut events = Events::with_capacity(1024);
    let mut conns: Vec<Option<Conn>> = Vec::new();
    let mut free: Vec<usize> = Vec::new();
    // One read buffer for the whole thread: readiness tells us data is
    // there, so we read it at once and keep only leftovers per client.
    let mut scratch = vec![0u8; 64 * 1024];
    loop {
        poll.poll(&mut events, None)?;
        for ev in events.iter() {
            if ev.token() == LISTENER {
                accept_all(&listener, &poll, &mut conns, &mut free)?;
                continue;
            }
            let i = ev.token().0;
            let Some(c) = conns[i].as_mut() else { continue };
            let mut open = true;
            if ev.is_readable() {
                open = on_readable(c, store, &mut scratch);
            }
            if open && ev.is_writable() && !c.out.is_empty() {
                open = flush(c);
            }
            if !open {
                let mut c = conns[i].take().unwrap();
                poll.registry().deregister(&mut c.sock)?;
                free.push(i); // dropping c closes the socket
            }
        }
    }
}

fn accept_all(
    l: &TcpListener,
    poll: &Poll,
    conns: &mut Vec<Option<Conn>>,
    free: &mut Vec<usize>,
) -> std::io::Result<()> {
    loop {
        let mut sock = match l.accept() {
            Ok((s, _)) => s,
            Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(()),
            Err(e) => return Err(e),
        };
        kvnet::nodelay(sock.as_raw_fd())?;
        let i = free.pop().unwrap_or_else(|| {
            conns.push(None);
            conns.len() - 1
        });
        // Edge-triggered: one event per change, so we must read until the
        // socket is empty, and we ask for WRITABLE up front.
        let both = Interest::READABLE | Interest::WRITABLE;
        poll.registry().register(&mut sock, Token(i), both)?;
        let (pending, out) = (Vec::new(), Vec::new());
        conns[i] = Some(Conn { sock, pending, out });
    }
}

/// Read what the socket has, run the commands, send the replies.
/// Returns false when the connection is finished.
fn on_readable(c: &mut Conn, store: &Store, scratch: &mut [u8]) -> bool {
    loop {
        let n = match c.sock.read(scratch) {
            Ok(0) => return false,
            Ok(n) => n,
            Err(e) if e.kind() == ErrorKind::WouldBlock => return true,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(_) => return false,
        };
        let input: &[u8] = if c.pending.is_empty() {
            &scratch[..n]
        } else {
            c.pending.extend_from_slice(&scratch[..n]);
            &c.pending
        };
        let exec = |cmd: &_, out: &mut _| {
            store.execute(cmd, out);
        };
        let used = match kvnet::execute_all(input, &mut c.out, exec) {
            Ok(used) => used,
            Err(_) => return false,
        };
        let rest = input[used..].to_vec();
        c.pending = rest;
        if !flush(c) {
            return false;
        }
        // A short read means the socket is empty now: skip the read that
        // would only return EAGAIN. New data will raise a new edge.
        if n < scratch.len() {
            return true;
        }
    }
}

/// Write as much of `out` as the socket takes; keep the rest for the next
/// WRITABLE event. Returns false on a broken connection.
fn flush(c: &mut Conn) -> bool {
    let mut done = 0;
    while done < c.out.len() {
        match c.sock.write(&c.out[done..]) {
            Ok(n) => done += n,
            Err(e) if e.kind() == ErrorKind::WouldBlock => break,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(_) => return false,
        }
    }
    c.out.drain(..done);
    true
}
