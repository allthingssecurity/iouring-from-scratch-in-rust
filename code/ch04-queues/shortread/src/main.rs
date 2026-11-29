//! When a read returns less than we asked for, or -EAGAIN.
use rawring::*;
use std::fs::File;
use std::os::fd::{AsRawFd, RawFd};
use std::time::Duration;
use std::{env, io, thread};

const ASK: u32 = 1 << 20; // every read asks for 1 MiB

/// Submit one read and wait for its CQE.
fn read(ring: &mut Ring, fd: RawFd, buf: &mut [u8], off: u64, rw: u32)
    -> io::Result<i32> {
    let sqe = ring.next_sqe().expect("SQ full");
    prep_rw(sqe, IORING_OP_READ, fd, buf.as_ptr(), ASK, off, 1);
    sqe.op_flags = rw;
    // Safety: buf outlives the read; we wait for the CQE right here.
    unsafe { ring.submit_and_wait(1)? };
    Ok(ring.reap().expect("CQE").res)
}

fn show(what: &str, res: i32) {
    let note = match -res {
        libc::EAGAIN => " (-EAGAIN)",
        _ => "",
    };
    println!("{what:<48} res {res}{note}");
}

fn pipe(flags: i32) -> (RawFd, RawFd) {
    let mut fds = [0; 2];
    // Safety: fds has room for the two descriptors.
    assert_eq!(unsafe { libc::pipe2(fds.as_mut_ptr(), flags) }, 0);
    (fds[0], fds[1])
}

fn write(fd: RawFd, data: &[u8]) {
    // Safety: data is valid for data.len() bytes.
    unsafe { libc::write(fd, data.as_ptr().cast(), data.len()) };
}

/// Drop the file's pages from the page cache (no root needed, but only
/// clean pages go, hence the fsync), and switch off readahead.
fn evict(f: &File) {
    let fd = f.as_raw_fd();
    // Safety: plain syscalls on an open fd.
    unsafe {
        libc::fsync(fd);
        libc::posix_fadvise(fd, 0, 0, libc::POSIX_FADV_DONTNEED);
        libc::posix_fadvise(fd, 0, 0, libc::POSIX_FADV_RANDOM);
    }
}

/// How much of the file is in the page cache, in KiB (mincore).
fn cached_kib(f: &File, size: u64) -> usize {
    let len = size as usize;
    // Safety: a private read-only mapping we unmap before returning;
    // vec has one byte per 4 KiB page, as mincore wants.
    unsafe {
        let p = libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ,
            libc::MAP_SHARED, f.as_raw_fd(), 0);
        let mut vec = vec![0u8; len.div_ceil(4096)];
        libc::mincore(p, len, vec.as_mut_ptr());
        libc::munmap(p, len);
        vec.iter().filter(|&&b| b & 1 == 1).count() * 4
    }
}

fn main() -> io::Result<()> {
    let path = env::args().nth(1).expect("usage: shortread FILE (4 MiB)");
    let f = File::open(&path)?;
    let size = f.metadata()?.len();
    let mut ring = Ring::new(4)?;
    let mut buf = vec![0u8; ASK as usize];
    let fd = f.as_raw_fd();

    show("file, 1 MiB at size - 100", read(&mut ring, fd, &mut buf,
        size - 100, 0)?);
    show("file, 1 MiB at size (end of file)", read(&mut ring, fd,
        &mut buf, size, 0)?);
    evict(&f);
    show("file not cached, 1 MiB", read(&mut ring, fd, &mut buf, 0, 0)?);
    evict(&f);
    println!("after fsync + POSIX_FADV_DONTNEED: {} KiB cached",
        cached_kib(&f, size));
    show("file not cached, 1 MiB, RWF_NOWAIT", read(&mut ring, fd,
        &mut buf, 0, RWF_NOWAIT)?);
    thread::sleep(Duration::from_millis(500));
    println!("500 ms after the -EAGAIN: {} KiB cached",
        cached_kib(&f, size));
    show("the same read again, RWF_NOWAIT", read(&mut ring, fd,
        &mut buf, 0, RWF_NOWAIT)?);

    let (r, w) = pipe(0);
    write(w, b"0123456789");
    show("pipe holding 10 bytes", read(&mut ring, r, &mut buf, 0, 0)?);
    show("empty pipe, RWF_NOWAIT", read(&mut ring, r, &mut buf, 0,
        RWF_NOWAIT)?);

    // An empty O_NONBLOCK pipe: read(2) would fail with EAGAIN at once.
    let (rn, wn) = pipe(libc::O_NONBLOCK);
    let sqe = ring.next_sqe().expect("SQ full");
    prep_rw(sqe, IORING_OP_READ, rn, buf.as_ptr(), ASK, 0, 2);
    // Safety: buf outlives the read; we wait for its CQE below.
    unsafe { ring.submit_and_wait(0)? };
    thread::sleep(Duration::from_millis(200));
    println!("empty pipe, O_NONBLOCK: after 200 ms, CQEs ready: {}",
        ring.cq_ready());
    write(wn, b"late");
    ring.enter(0, 1, IORING_ENTER_GETEVENTS)?;
    show("  ...after the writer sends 4 bytes", ring.reap().unwrap().res);
    Ok(())
}
