//! List the io_uring opcodes this kernel supports, with IORING_REGISTER_PROBE,
//! next to the release whose uapi header first named each one.
//! Usage: opprobe
use io_uring::IoUring;
use std::os::fd::AsRawFd;

const IORING_REGISTER_PROBE: libc::c_uint = 8;
const IO_URING_OP_SUPPORTED: u16 = 1;

// The kernel's struct io_uring_probe with room for all 256 opcodes.
#[repr(C)]
struct Probe {
    last_op: u8,
    ops_len: u8,
    resv: u16,
    resv2: [u32; 3],
    ops: [ProbeOp; 256],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ProbeOp {
    op: u8,
    resv: u8,
    flags: u16,
    resv2: u32,
}

// Opcode names in enum order, and the first kernel release whose
// include/uapi/linux/io_uring.h names them.
const OPS: [(&str, &str); 65] = [
    ("NOP", "5.1"), ("READV", "5.1"), ("WRITEV", "5.1"),
    ("FSYNC", "5.1"), ("READ_FIXED", "5.1"), ("WRITE_FIXED", "5.1"),
    ("POLL_ADD", "5.1"), ("POLL_REMOVE", "5.1"), ("SYNC_FILE_RANGE", "5.2"),
    ("SENDMSG", "5.3"), ("RECVMSG", "5.3"), ("TIMEOUT", "5.4"),
    ("TIMEOUT_REMOVE", "5.5"), ("ACCEPT", "5.5"), ("ASYNC_CANCEL", "5.5"),
    ("LINK_TIMEOUT", "5.5"), ("CONNECT", "5.5"), ("FALLOCATE", "5.6"),
    ("OPENAT", "5.6"), ("CLOSE", "5.6"), ("FILES_UPDATE", "5.6"),
    ("STATX", "5.6"), ("READ", "5.6"), ("WRITE", "5.6"),
    ("FADVISE", "5.6"), ("MADVISE", "5.6"), ("SEND", "5.6"),
    ("RECV", "5.6"), ("OPENAT2", "5.6"), ("EPOLL_CTL", "5.6"),
    ("SPLICE", "5.7"), ("PROVIDE_BUFFERS", "5.7"), ("REMOVE_BUFFERS", "5.7"),
    ("TEE", "5.8"), ("SHUTDOWN", "5.11"), ("RENAMEAT", "5.11"),
    ("UNLINKAT", "5.11"), ("MKDIRAT", "5.15"), ("SYMLINKAT", "5.15"),
    ("LINKAT", "5.15"), ("MSG_RING", "5.18"), ("FSETXATTR", "5.19"),
    ("SETXATTR", "5.19"), ("FGETXATTR", "5.19"), ("GETXATTR", "5.19"),
    ("SOCKET", "5.19"), ("URING_CMD", "5.19"), ("SEND_ZC", "6.0"),
    ("SENDMSG_ZC", "6.1"), ("READ_MULTISHOT", "6.7"), ("WAITID", "6.7"),
    ("FUTEX_WAIT", "6.7"), ("FUTEX_WAKE", "6.7"), ("FUTEX_WAITV", "6.7"),
    ("FIXED_FD_INSTALL", "6.8"), ("FTRUNCATE", "6.9"), ("BIND", "6.11"),
    ("LISTEN", "6.11"), ("RECV_ZC", "6.15"), ("EPOLL_WAIT", "6.15"),
    ("READV_FIXED", "6.15"), ("WRITEV_FIXED", "6.15"), ("PIPE", "6.16"),
    ("NOP128", "6.19"), ("URING_CMD128", "6.19"),
];

fn main() -> std::io::Result<()> {
    let ring = IoUring::new(2)?;
    // Safety: all-zero bytes are a valid Probe (integers and arrays only).
    let mut p: Box<Probe> = Box::new(unsafe { std::mem::zeroed() });
    // Safety: p points at a probe with room for the 256 entries we pass.
    let r = unsafe {
        libc::syscall(libc::SYS_io_uring_register, ring.as_raw_fd(),
                      IORING_REGISTER_PROBE, &mut *p as *mut Probe, 256)
    };
    if r < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let rel = std::fs::read_to_string("/proc/sys/kernel/osrelease")?;
    println!("kernel {}: last_op {}, ops_len {}", rel.trim(),
             p.last_op, p.ops_len);
    println!("{:>3}  {:<18} {:<6} {}", "op", "IORING_OP_", "since", "here");
    let mut yes = 0;
    for i in 0..(p.ops_len as usize).max(OPS.len()) {
        let ok = i < p.ops_len as usize
            && p.ops[i].flags & IO_URING_OP_SUPPORTED != 0;
        yes += ok as usize;
        let (name, since) = OPS.get(i).copied().unwrap_or(("?", "?"));
        let here = if ok { "yes" } else { "no" };
        println!("{i:>3}  {name:<18} {since:<6} {here}");
    }
    println!("{yes} of {} opcodes supported", OPS.len());
    Ok(())
}
