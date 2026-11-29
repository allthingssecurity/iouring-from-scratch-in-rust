//! Linked requests: what IOSQE_IO_LINK, IOSQE_IO_HARDLINK and IOSQE_IO_DRAIN
//! do when every request succeeds, and when one in the middle fails.
use cqeshow::reap;
use io_uring::{opcode, squeue::Entry, squeue::Flags, types, IoUring};
use std::{fs::File, io::Write, os::fd::AsRawFd, time::Instant};

/// Push all SQEs, submit them with one enter, print the completions.
fn run(ring: &mut IoUring, title: &str, sqes: &[Entry], names: &[&str]) {
    println!("== {title}");
    // Safety: every buffer and timespec the SQEs point to lives in the
    // caller's frame until reap() has seen all completions.
    unsafe { ring.submission().push_multiple(sqes).expect("SQ full") };
    reap(ring, sqes.len(), names, Instant::now());
}

fn main() -> std::io::Result<()> {
    let mut ring = IoUring::new(16)?;
    let file = File::create("/tmp/ch07-chain.txt")?;
    let fd = types::Fd(file.as_raw_fd());
    let bad = types::Fd(-1); // no such file descriptor: the read fails
    let (hello, world) = (b"hello\n", b"world\n");
    let mut buf = vec![0u8; 4096];
    let names = ["write hello", "read fd -1", "fsync", "write world"];

    for (title, link) in [
        ("IO_LINK: a failure cancels the rest", Flags::IO_LINK),
        ("IO_HARDLINK: the chain goes on", Flags::IO_HARDLINK),
    ] {
        let sqes = [
            opcode::Write::new(fd, hello.as_ptr(), 6).offset(0)
                .build().flags(link).user_data(0),
            opcode::Read::new(bad, buf.as_mut_ptr(), 16)
                .build().flags(link).user_data(1),
            opcode::Fsync::new(fd).build().flags(link).user_data(2),
            opcode::Write::new(fd, world.as_ptr(), 6).offset(6)
                .build().user_data(3), // last in the chain: no flag
        ];
        run(&mut ring, title, &sqes, &names);
    }

    // A read that returns fewer bytes than asked for also breaks a link.
    let mut small = File::create("/tmp/ch07-small.txt")?;
    small.write_all(&[b'x'; 100])?;
    let small = File::open("/tmp/ch07-small.txt")?;
    let sfd = types::Fd(small.as_raw_fd());
    let sqes = [
        opcode::Read::new(sfd, buf.as_mut_ptr(), 4096).offset(0)
            .build().flags(Flags::IO_LINK).user_data(0),
        opcode::Write::new(fd, buf.as_ptr(), 100).offset(12)
            .build().user_data(1),
    ];
    let names = ["read 4096 of 100 B", "write the copy"];
    run(&mut ring, "short read in a chain", &sqes, &names);

    // Drain: B waits for everything submitted before it, C waits for B.
    let ts = types::Timespec::new().nsec(200_000_000);
    let sqes = [
        opcode::Timeout::new(&ts).build().user_data(0),
        opcode::Nop::new().build().user_data(1),
        opcode::Nop::new().build().flags(Flags::IO_DRAIN).user_data(2),
        opcode::Nop::new().build().user_data(3),
    ];
    let names = ["timeout 200 ms", "nop A", "nop B (drain)", "nop C"];
    run(&mut ring, "IO_DRAIN behind a 200 ms timeout", &sqes, &names);
    println!("the file holds {} bytes",
        std::fs::read_to_string("/tmp/ch07-chain.txt")?.len());
    Ok(())
}
