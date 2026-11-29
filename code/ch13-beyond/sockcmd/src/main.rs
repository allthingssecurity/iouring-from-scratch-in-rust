//! Socket ioctls and options through IORING_OP_URING_CMD, next to the
//! system calls that do the same. GETSOCKNAME (kernel 6.19) has no builder
//! in the io-uring crate 0.7.16, so we write that SQE ourselves.
//! Usage: sockcmd
use io_uring::{opcode, squeue, types::Fd, IoUring};
use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::os::fd::{AsRawFd, RawFd};

// enum io_uring_socket_op in include/uapi/linux/io_uring.h (kernel 7.0)
const SIOCINQ: u32 = 0;
const SIOCOUTQ: u32 = 1;
const GETSOCKNAME: u32 = 5;

// The 64-byte SQE, with the field names the socket commands use.
#[repr(C)]
#[derive(Default)]
struct RawSqe {
    opcode: u8,
    flags: u8,
    ioprio: u16,
    fd: i32,
    cmd_op: u32,
    pad1: u32,
    addr: u64,   // GETSOCKNAME: where the address goes
    len: u32,
    cmd_flags: u32,
    user_data: u64,
    buf_index: u16,
    personality: u16,
    optlen: u32, // GETSOCKNAME: 0 for our end, 1 for the peer
    addr3: u64,  // GETSOCKNAME: pointer to the address length
    pad2: u64,
}

fn getsockname_sqe(fd: RawFd, sa: *mut libc::sockaddr_in,
                   len: *mut libc::socklen_t, peer: u32) -> squeue::Entry {
    let raw = RawSqe {
        opcode: opcode::UringCmd16::CODE, fd, cmd_op: GETSOCKNAME,
        addr: sa as u64, addr3: len as u64, optlen: peer,
        ..Default::default()
    };
    // Safety: RawSqe has the kernel's SQE layout and squeue::Entry wraps
    // exactly that (transmute checks the sizes match).
    unsafe { std::mem::transmute::<RawSqe, squeue::Entry>(raw) }
}

fn run(ring: &mut IoUring, e: squeue::Entry) -> i32 {
    // Safety: every pointer in e refers to locals of main that outlive
    // this call, which waits for the completion.
    unsafe { ring.submission().push(&e).unwrap() };
    ring.submit_and_wait(1).unwrap();
    ring.completion().next().unwrap().result()
}

fn port(sa: &libc::sockaddr_in) -> u16 {
    u16::from_be(sa.sin_port)
}

fn main() -> std::io::Result<()> {
    let mut ring = IoUring::new(4)?;
    let l = TcpListener::bind("127.0.0.1:0")?;
    let mut c = TcpStream::connect(l.local_addr()?)?;
    let (s, _) = l.accept()?;
    c.write_all(&[7u8; 1000])?; // the server end does not read them
    let (sfd, cfd) = (s.as_raw_fd(), c.as_raw_fd());

    let cmd = |fd, op| opcode::UringCmd16::new(Fd(fd), op).build();
    let inq = run(&mut ring, cmd(sfd, SIOCINQ));
    let outq = run(&mut ring, cmd(cfd, SIOCOUTQ));
    let mut n = 0i32;
    unsafe { libc::ioctl(sfd, libc::FIONREAD, &mut n) };
    println!("bytes waiting to be read:  uring_cmd {inq:>7}, ioctl {n:>7}");
    println!("bytes not yet acked:       uring_cmd {outq:>7}");

    let mut v = 0i32;
    let get = opcode::GetSockOpt::new(Fd(sfd), libc::SOL_SOCKET as u32,
        libc::SO_RCVBUF as u32, &mut v as *mut i32 as *mut _, 4);
    let r = run(&mut ring, get.build());
    let (mut w, mut wl) = (0i32, 4 as libc::socklen_t);
    unsafe {
        libc::getsockopt(sfd, libc::SOL_SOCKET, libc::SO_RCVBUF,
                         &mut w as *mut i32 as *mut _, &mut wl)
    };
    println!("SO_RCVBUF:                 uring_cmd {v:>7}, syscall {w:>7} \
              (result {r})");

    for peer in [0, 1] {
        let mut sa: libc::sockaddr_in = unsafe { std::mem::zeroed() };
        let mut len = std::mem::size_of_val(&sa) as libc::socklen_t;
        let r = run(&mut ring, getsockname_sqe(cfd, &mut sa, &mut len, peer));
        let (what, std_port) = if peer == 0 {
            ("client's own port", c.local_addr()?.port())
        } else {
            ("client's peer port", c.peer_addr()?.port())
        };
        println!("{what:<26} uring_cmd {:>7}, std {std_port:>7} (result {r})",
                 port(&sa));
    }
    Ok(())
}
