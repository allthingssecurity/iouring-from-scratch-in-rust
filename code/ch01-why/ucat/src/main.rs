//! Copy a file to stdout through io_uring: one 64 KiB read at a time.
use io_uring::{opcode, types, IoUring};
use std::io::{self, Write};
use std::os::fd::{AsFd, AsRawFd};
use std::{env, fs::File};

fn main() -> io::Result<()> {
    let path = env::args().nth(1).expect("usage: ucat FILE");
    let file = File::open(path)?;
    let fd = types::Fd(file.as_raw_fd());
    let mut ring = IoUring::new(8)?;
    let mut buf = vec![0u8; 64 * 1024];
    // Rust's Stdout is line-buffered even into a pipe: it would split each
    // 64 KiB block at its last newline. Write to a plain File on fd 1.
    let mut out = File::from(io::stdout().as_fd().try_clone_to_owned()?);
    let mut offset = 0u64;
    loop {
        let len = buf.len() as u32;
        let read = opcode::Read::new(fd, buf.as_mut_ptr(), len)
            .offset(offset)
            .build()
            .user_data(1);
        // Safety: buf lives until we have the completion, a few lines down.
        unsafe { ring.submission().push(&read).expect("SQ full") };
        ring.submit_and_wait(1)?;
        let cqe = ring.completion().next().expect("no CQE");
        let n = cqe.result();
        if n < 0 {
            return Err(io::Error::from_raw_os_error(-n));
        }
        if n == 0 {
            return Ok(()); // end of file
        }
        out.write_all(&buf[..n as usize])?;
        offset += n as u64;
    }
}
