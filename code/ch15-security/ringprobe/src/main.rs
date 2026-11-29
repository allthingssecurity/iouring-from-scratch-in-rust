//! Ask the kernel for one io_uring and print what it answered. Chapter 15
//! runs it under each setting of kernel.io_uring_disabled, as a member of
//! kernel.io_uring_group or not, and inside a Docker container.
//! Usage: ringprobe [hold SECS]
//!   hold: keep the ring SECS seconds, then submit a NOP through it, to
//!   show that the sysctl only guards the creation of new rings.
use io_uring::{opcode, IoUring};
use std::{env, io, thread, time::Duration};

fn errno_name(e: &io::Error) -> &'static str {
    match e.raw_os_error() {
        Some(libc::EPERM) => "EPERM",
        Some(libc::EACCES) => "EACCES",
        Some(libc::ENOSYS) => "ENOSYS",
        Some(libc::EINVAL) => "EINVAL",
        Some(libc::ENOMEM) => "ENOMEM",
        _ => "?",
    }
}

fn main() {
    // Safety: getuid and getgid cannot fail and touch no memory.
    let (uid, gid) = unsafe { (libc::getuid(), libc::getgid()) };
    let mut ring = match IoUring::new(4) {
        Ok(r) => {
            println!("uid {uid} gid {gid}: io_uring_setup ok");
            r
        }
        Err(e) => {
            println!(
                "uid {uid} gid {gid}: io_uring_setup failed: {} ({e})",
                errno_name(&e)
            );
            std::process::exit(1);
        }
    };
    let args: Vec<String> = env::args().collect();
    if args.get(1).map(String::as_str) != Some("hold") {
        return;
    }
    let secs = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(5);
    thread::sleep(Duration::from_secs(secs));
    let nop = opcode::Nop::new().build().user_data(7);
    // Safety: a NOP carries no buffer the kernel could write into.
    unsafe { ring.submission().push(&nop).expect("SQ full") };
    ring.submit_and_wait(1).expect("io_uring_enter");
    let cqe = ring.completion().next().expect("no CQE");
    println!("after {secs} s: NOP on the old ring, result {}", cqe.result());
}
