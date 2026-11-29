//! Chapter 11's runtime at work, and the bug it exists to avoid.
//!   rtdemo timers          three tasks, three timers, one ring
//!   rtdemo naive           a receive that borrows its buffer, then times out
//!   rtdemo owned-nocancel  an owned buffer, kept alive, but no cancel
//!   rtdemo owned           an owned buffer, kept alive and cancelled
use std::future::Future;
use std::io::Write;
use std::os::fd::AsRawFd;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::{Duration, Instant};
use uringrt::net::TcpStream;
use uringrt::time::{sleep, timeout};

fn main() {
    let mode = std::env::args().nth(1).unwrap_or("timers".into());
    let cfg = uringrt::Config::default();
    uringrt::block_on(cfg, 0, async move {
        match mode.as_str() {
            "timers" => timers().await,
            "naive" => naive(peer()).await,
            "owned-nocancel" => {
                uringrt::set_cancel_on_drop(false);
                owned(peer()).await
            }
            _ => owned(peer()).await,
        }
        println!("{:?}", uringrt::stats());
    })
    .unwrap();
}

async fn timers() {
    let t0 = Instant::now();
    for (name, ms) in [("a", 30), ("b", 10), ("c", 20)] {
        uringrt::spawn(async move {
            sleep(Duration::from_millis(ms)).await;
            println!("task {name}: slept {ms} ms, woke at {:?}", t0.elapsed());
        });
    }
    sleep(Duration::from_millis(50)).await;
}

/// A connected socket whose other end writes 24 bytes after 300 ms and
/// 14 more after 500 ms.
fn peer() -> TcpStream {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mut c = std::net::TcpStream::connect(l.local_addr().unwrap()).unwrap();
    let (s, _) = l.accept().unwrap();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        c.write_all(b"LATE BYTES FROM THE PEER").unwrap();
        std::thread::sleep(Duration::from_millis(200));
        c.write_all(b"SECOND MESSAGE").unwrap();
        std::thread::sleep(Duration::from_secs(3));
    });
    TcpStream::from_std(s)
}

/// The naive design: the future borrows the caller's buffer, as a read()
/// in a readiness runtime would, and dropping it just forgets the SQE.
struct NaiveRecv<'a> {
    fd: i32,
    buf: &'a mut [u8],
    slot: Option<usize>,
}

impl Future for NaiveRecv<'_> {
    type Output = i32;
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<i32> {
        let slot = match self.slot {
            Some(s) => s,
            None => {
                let (p, n) = (self.buf.as_mut_ptr(), self.buf.len() as u32);
                let fd = io_uring::types::Fd(self.fd);
                let e = io_uring::opcode::Recv::new(fd, p, n).build();
                // Safety: NOT safe. This promise breaks when the future is
                // dropped early; that is what the demo shows.
                let s = unsafe { uringrt::raw::submit(e) };
                self.slot = Some(s);
                s
            }
        };
        let r = uringrt::raw::poll(slot, cx);
        if r.is_ready() {
            self.slot = None;
        }
        r
    }
}

impl Drop for NaiveRecv<'_> {
    fn drop(&mut self) {
        if let Some(s) = self.slot {
            uringrt::raw::abandon(s); // the borrow ends; the kernel's doesn't
        }
    }
}

async fn naive(s: TcpStream) {
    let mut buf = vec![b'.'; 32];
    let recv = NaiveRecv { fd: s.as_raw_fd(), buf: &mut buf, slot: None };
    let r = timeout(Duration::from_millis(100), recv).await;
    println!("t=100 ms  recv gave up: {:?}", r.err().unwrap());
    // The borrow is over, so safe code may reuse the buffer.
    buf.copy_from_slice(b"our own data, written at 100 ms!");
    println!("t=100 ms  buf = {:?}", String::from_utf8_lossy(&buf));
    sleep(Duration::from_millis(500)).await;
    println!("t=600 ms  buf = {:?}", String::from_utf8_lossy(&buf));
}

async fn owned(s: TcpStream) {
    let buf = vec![b'.'; 32];
    let r = timeout(Duration::from_millis(100), s.recv(buf)).await;
    println!("t=100 ms  first recv gave up: {:?}", r.err().unwrap());
    // Read again: do the 24 late bytes reach this receive?
    let t = Duration::from_millis(1000);
    match timeout(t, s.recv(vec![b'.'; 32])).await {
        Ok((Ok(n), b)) => println!("second recv: {n} bytes {:?}",
            String::from_utf8_lossy(&b[..n])),
        Ok((Err(e), _)) => println!("second recv: {e}"),
        Err(_) => println!("second recv: nothing within 1 s"),
    }
    // Busy elsewhere while the second message arrives (t=500 ms), with no
    // receive of ours in flight, then read it at t=700 ms.
    sleep(Duration::from_millis(400)).await;
    match timeout(t, s.recv(vec![b'.'; 32])).await {
        Ok((Ok(n), b)) => println!("third recv: {n} bytes {:?}",
            String::from_utf8_lossy(&b[..n])),
        Ok((Err(e), _)) => println!("third recv: {e}"),
        Err(_) => println!("third recv: nothing within 1 s"),
    }
}
