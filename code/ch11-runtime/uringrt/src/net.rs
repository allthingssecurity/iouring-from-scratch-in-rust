//! TCP on the runtime. Every call moves its buffer into the operation and
//! gets it back with the result (the owned-buffer style of tokio-uring and
//! monoio), or lets the kernel pick a buffer from the ring.
use crate::{driver, Op};
use io_uring::{opcode, types};
use std::io;
use std::os::fd::{AsRawFd, IntoRawFd, RawFd};

fn result(res: i32) -> io::Result<usize> {
    if res < 0 {
        Err(io::Error::from_raw_os_error(-res))
    } else {
        Ok(res as usize)
    }
}

pub struct TcpListener {
    fd: RawFd,
}

impl TcpListener {
    /// A listener on `addr` that other threads may also open (SO_REUSEPORT).
    pub fn bind(addr: &str) -> io::Result<TcpListener> {
        Ok(TcpListener { fd: kvnet::listener(addr, 4096)?.into_raw_fd() })
    }

    pub async fn accept(&self) -> io::Result<TcpStream> {
        let e = opcode::Accept::new(types::Fd(self.fd), std::ptr::null_mut(),
            std::ptr::null_mut()).build();
        // Safety: accept with no address to fill points at no memory.
        let done = unsafe { Op::new(e, ()) }.await;
        let fd = result(done.res)? as RawFd;
        kvnet::nodelay(fd)?;
        Ok(TcpStream { fd })
    }
}

pub struct TcpStream {
    fd: RawFd,
}

impl AsRawFd for TcpStream {
    fn as_raw_fd(&self) -> RawFd {
        self.fd
    }
}

impl TcpStream {
    /// Wrap a connected socket (used by the demo, which connects with std).
    pub fn from_std(s: std::net::TcpStream) -> TcpStream {
        TcpStream { fd: s.into_raw_fd() }
    }

    /// Receive into `buf` (all of its length); returns the buffer.
    pub async fn recv(&self, mut buf: Vec<u8>) -> (io::Result<usize>, Vec<u8>) {
        let (p, len) = (buf.as_mut_ptr(), buf.len() as u32);
        let e = opcode::Recv::new(types::Fd(self.fd), p, len).build();
        // Safety: the SQE points into `buf`, which the Op owns from now on.
        let done = unsafe { Op::new(e, buf) }.await;
        (result(done.res), done.data)
    }

    /// Receive into a buffer the kernel picks from this thread's ring.
    pub async fn recv_select(&self) -> io::Result<RingBuf> {
        loop {
            let e = opcode::Recv::new(types::Fd(self.fd), std::ptr::null_mut(),
                0).buf_group(crate::BGID).build()
                .flags(io_uring::squeue::Flags::BUFFER_SELECT);
            // Safety: the kernel writes only into a ring buffer, which the
            // ring owns; we own nothing that could go away.
            let done = unsafe { Op::new(e, ()) }.await;
            if done.res == -libc::ENOBUFS {
                driver::STATS.with(|s| s.nobufs.set(s.nobufs.get() + 1));
                crate::yield_now().await; // ring empty: let others return
                continue;
            }
            let n = result(done.res)?;
            let Some(bid) = io_uring::cqueue::buffer_select(done.flags) else {
                return Ok(RingBuf { bid: None, ptr: std::ptr::null(), len: 0 });
            };
            let ptr = driver::with(|d| d.bufs.get(bid, n).as_ptr());
            return Ok(RingBuf { bid: Some(bid), ptr, len: n });
        }
    }

    /// Send all of `buf`, again after a partial send; returns the buffer.
    pub async fn send_all(&self, buf: Vec<u8>) -> (io::Result<()>, Vec<u8>) {
        let mut buf = buf;
        let mut off = 0;
        while off < buf.len() {
            let rest = &buf[off..];
            let e = opcode::Send::new(types::Fd(self.fd), rest.as_ptr(),
                rest.len() as u32).build();
            // Safety: the SQE points into `buf`, which the Op owns.
            let done = unsafe { Op::new(e, buf) }.await;
            buf = done.data;
            match result(done.res) {
                Ok(n) => off += n,
                Err(e) => return (Err(e), buf),
            }
        }
        (Ok(()), buf)
    }
}

impl Drop for TcpStream {
    fn drop(&mut self) {
        // Closing does not cancel operations still in flight on this fd
        // (they hold their own reference to the socket); dropped futures
        // cancel themselves.
        // Safety: we own the descriptor.
        unsafe { libc::close(self.fd) };
    }
}

/// Bytes the kernel received into one of the ring's buffers. Dropping it
/// hands the buffer back to the ring.
pub struct RingBuf {
    bid: Option<u16>,
    ptr: *const u8,
    len: usize,
}

impl std::ops::Deref for RingBuf {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        if self.len == 0 {
            return &[];
        }
        // Safety: the ring's memory never moves and lives as long as the
        // thread's driver; nobody else uses buffer `bid` until we drop.
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }
}

impl Drop for RingBuf {
    fn drop(&mut self) {
        if let Some(bid) = self.bid {
            let _ = driver::DRIVER.try_with(|d| {
                if let Some(d) = d.borrow_mut().as_mut() {
                    d.bufs.push(bid);
                }
            });
        }
    }
}
