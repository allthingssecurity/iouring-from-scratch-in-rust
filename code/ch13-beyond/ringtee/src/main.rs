//! Copy SRC to two files at once without the bytes entering user space:
//! splice the file into pipe A, tee A into pipe B, splice A to OUT1 and B
//! to OUT2, as one linked chain per 64 KiB. Both pipes come from
//! IORING_OP_PIPE (kernel 6.16).
//! Usage: ringtee SRC OUT1 OUT2
use io_uring::{opcode, squeue::Flags, types::Fd, IoUring};
use std::fs::{File, OpenOptions};
use std::os::fd::AsRawFd;
use std::{env, io};

const CHUNK: u32 = 64 * 1024; // a pipe holds 16 pages by default

fn main() -> io::Result<()> {
    let a: Vec<String> = env::args().collect();
    let src = File::open(&a[1])?;
    let open = |p: &str| OpenOptions::new().write(true).create(true)
        .truncate(true).open(p);
    let (o1, o2) = (open(&a[2])?, open(&a[3])?);
    let size = src.metadata()?.len();
    let mut ring = IoUring::new(8)?;
    let (mut pa, mut pb) = ([-1i32; 2], [-1i32; 2]);
    for p in [&mut pa, &mut pb] {
        // Safety: p outlives the PIPE request, which we wait for here.
        unsafe { ring.submission().push(&opcode::Pipe::new(p.as_mut_ptr())
            .build())
            .unwrap() };
        ring.submit_and_wait(1)?;
        let r = ring.completion().next().unwrap().result();
        if r < 0 {
            return Err(io::Error::from_raw_os_error(-r));
        }
    }
    let (s, d1, d2) = (src.as_raw_fd(), o1.as_raw_fd(), o2.as_raw_fd());
    let mut off = 0u64;
    let mut rounds = 0;
    while off < size {
        let len = CHUNK.min((size - off) as u32);
        let chain = [
            opcode::Splice::new(Fd(s), off as i64, Fd(pa[1]), -1, len).build(),
            opcode::Tee::new(Fd(pa[0]), Fd(pb[1]), len).build(),
            opcode::Splice::new(Fd(pa[0]), -1, Fd(d1), off as i64, len).build(),
            opcode::Splice::new(Fd(pb[0]), -1, Fd(d2), off as i64, len).build(),
        ];
        for (i, e) in chain.into_iter().enumerate() {
            let e = if i < 3 { e.flags(Flags::IO_LINK) } else { e };
            // Safety: splice and tee name only file descriptors.
            unsafe { ring.submission().push(&e.user_data(i as u64)).unwrap() };
        }
        ring.submit_and_wait(4)?;
        for c in ring.completion() {
            // A short splice breaks the chain; the rest come back -ECANCELED.
            if c.result() != len as i32 {
                eprintln!("step {} returned {}", c.user_data(), c.result());
                std::process::exit(1);
            }
        }
        off += len as u64;
        rounds += 1;
    }
    println!("{size} bytes to two files in {rounds} linked chains of 4 SQEs");
    Ok(())
}
