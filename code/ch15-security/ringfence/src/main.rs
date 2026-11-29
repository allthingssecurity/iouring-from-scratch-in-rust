//! A ring with a fence around it (IORING_REGISTER_RESTRICTIONS). We create
//! it disabled, register one file, allow exactly one opcode (READ) and
//! require every SQE to name a registered file, then enable it. Whoever
//! gets this ring afterwards can read that one file and do nothing else.
//! Usage: ringfence [--sqe-only]
//!   --sqe-only: leave out the rule for io_uring_register opcodes, which
//!   on Linux 7.0 leaves registering unrestricted (chapter 15 shows it).
use io_uring::register::Restriction;
use io_uring::{opcode, squeue, types, IoUring};
use std::{ffi::CString, fs::File, os::fd::AsRawFd};

const IORING_REGISTER_PROBE: u8 = 8; // from <linux/io_uring.h>

fn run(ring: &mut IoUring, what: &str, sqe: squeue::Entry) {
    // Safety: the buffers and strings each SQE points to are locals of
    // main that outlive this call, and we wait for the CQE here.
    unsafe { ring.submission().push(&sqe).expect("SQ full") };
    ring.submit_and_wait(1).expect("io_uring_enter");
    let res = ring.completion().next().expect("no CQE").result();
    if res < 0 {
        let e = std::io::Error::from_raw_os_error(-res);
        println!("{what:<34} -> {res} ({e})");
    } else {
        println!("{what:<34} -> {res}");
    }
}

fn main() -> std::io::Result<()> {
    let mut ring = IoUring::builder().setup_r_disabled().build(8)?;
    let file = File::open("/etc/hosts")?;
    let sub = ring.submitter();
    // While the ring is disabled, registering is still unrestricted.
    sub.register_files(&[file.as_raw_fd()])?;
    let fixed = squeue::Flags::FIXED_FILE.bits();
    let mut rules = vec![
        Restriction::sqe_op(opcode::Read::CODE),
        Restriction::sqe_flags_required(fixed),
        Restriction::sqe_flags_allowed(0),
    ];
    let sqe_only = std::env::args().any(|a| a == "--sqe-only");
    if !sqe_only {
        // One allowed register opcode turns on the check for all others.
        rules.push(Restriction::register_op(IORING_REGISTER_PROBE));
    }
    sub.register_restrictions(&mut rules)?;
    sub.register_enable_rings()?;
    let reg = if sqe_only { "any" } else { "PROBE only" };
    println!("ring enabled: READ of registered files; register: {reg}");

    let mut buf = vec![0u8; 256];
    let read_fixed = opcode::Read::new(types::Fixed(0), buf.as_mut_ptr(), 256);
    run(&mut ring, "READ of registered file 0", read_fixed.build());
    let fd = types::Fd(file.as_raw_fd());
    let read_fd = opcode::Read::new(fd, buf.as_mut_ptr(), 256);
    run(&mut ring, "READ of a plain fd", read_fd.build());
    let path = CString::new("/etc/passwd").unwrap();
    let dir = types::Fd(libc::AT_FDCWD);
    let open = opcode::OpenAt::new(dir, path.as_ptr()).build();
    run(&mut ring, "OPENAT /etc/passwd", open);
    run(&mut ring, "NOP", opcode::Nop::new().build());
    let other = File::open("/etc/passwd")?;
    let upd = ring.submitter().register_files_update(0, &[other.as_raw_fd()]);
    match upd {
        Ok(n) => println!("{:<34} -> ok ({n})", "REGISTER_FILES_UPDATE"),
        Err(e) => println!("{:<34} -> {e}", "REGISTER_FILES_UPDATE"),
    }
    Ok(())
}
