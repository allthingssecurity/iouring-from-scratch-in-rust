//! A naive "safe" API over rawring, and the use-after-free it allows.
//! The kernel keeps the buffer's address after `read` returns; the
//! borrow checker thinks the borrow ended there.
use rawring::*;
use std::os::fd::RawFd;
use std::{env, io};

struct Naive {
    ring: Ring,
}

impl Naive {
    /// Looks safe: `buf` is borrowed only for the length of this call.
    fn read(&mut self, fd: RawFd, buf: &mut [u8]) -> io::Result<()> {
        let sqe = self.ring.next_sqe().expect("SQ full");
        prep_rw(sqe, IORING_OP_READ, fd, buf.as_ptr(), buf.len() as u32,
            0, 1);
        // Safety: none. Nothing makes buf outlive the read. This is the
        // bug the example is about.
        let n = unsafe { self.ring.flush() };
        self.ring.enter(n, 0, 0)?;
        Ok(())
    }

    fn wait(&mut self) -> io::Result<i32> {
        self.ring.enter(0, 1, IORING_ENTER_GETEVENTS)?;
        Ok(self.ring.reap().expect("CQE").res)
    }
}

fn main() -> io::Result<()> {
    let crash = env::args().nth(1).as_deref() == Some("crash");
    let mut fds = [0; 2];
    // Safety: fds has room for two descriptors.
    assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
    let (rd, wr) = (fds[0], fds[1]);
    let mut naive = Naive { ring: Ring::new(4)? };

    // A connection's receive buffer, with a read in flight on it.
    // (Vec::with_capacity is malloc; vec![0; n] would be calloc, which
    // does not reuse blocks from glibc's per-thread cache.)
    let spare: Vec<u8> = Vec::with_capacity(64);
    let mut request: Vec<u8> = Vec::with_capacity(64);
    request.resize(64, 0);
    naive.read(rd, &mut request)?;
    println!("read in flight into {:p}", request.as_ptr());
    if crash {
        println!("spare 64-byte block at {:p}", spare.as_ptr());
    }
    drop(spare); // freed blocks of one size form a list: request, spare
    drop(request); // the client went away; the compiler agrees

    // The allocator hands the same 64 bytes to the next user.
    let key = if crash {
        None
    } else {
        let k = b"key=7f3a9c1e5b2d8f4a6c0e2b4d6f8a1c3e";
        let mut v = Vec::with_capacity(64);
        v.extend_from_slice(k);
        v.resize(64, 0);
        println!("session key at  {:p}: {:?}", v.as_ptr(),
            String::from_utf8_lossy(&v[..k.len()]));
        Some(v)
    };

    let data = b"GET /cart HTTP/1.1\r\nHost: shop\r\n\r\n";
    // Safety: data is valid for data.len() bytes.
    unsafe { libc::write(wr, data.as_ptr().cast(), data.len()) };
    println!("read completed: res {}", naive.wait()?);
    match key {
        Some(v) => println!("session key now: {:?}",
            String::from_utf8_lossy(&v[..36])),
        None => {
            println!("the freed block was overwritten; allocating again");
            let a: Vec<u8> = Vec::with_capacity(64);
            println!("first malloc(64): {:p}", a.as_ptr());
            let b: Vec<u8> = Vec::with_capacity(64);
            println!("second malloc(64): {:p}", b.as_ptr());
        }
    }
    Ok(())
}
