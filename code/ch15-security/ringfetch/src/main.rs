//! Read a file and connect to a local TCP port, either with ordinary system
//! calls (--plain) or with io_uring operations (OPENAT, READ, SOCKET,
//! CONNECT, RECV). Chapter 15 runs both under strace, a seccomp filter,
//! audit rules, an io_uring tracepoint and AppArmor, to see which of them
//! notice the io_uring version. It is a lab program for defenders: it does
//! nothing a normal program could not do, it only does it through the ring.
//! Usage: ringfetch [--plain] [--deny-open] FILE PORT
use io_uring::{opcode, squeue, types, IoUring};
use std::ffi::CString;
use std::io::Read;
use std::{env, mem, net::TcpStream};

/// Submit one SQE, wait for its CQE, return the result (or -errno).
fn run(ring: &mut IoUring, sqe: squeue::Entry) -> i32 {
    // Safety: every caller keeps the buffers and strings the SQE points
    // to alive until this function returns, and it returns only after
    // the CQE for this SQE has arrived.
    unsafe { ring.submission().push(&sqe).expect("SQ full") };
    ring.submit_and_wait(1).expect("io_uring_enter");
    ring.completion().next().expect("no CQE").result()
}

fn show(what: &str, res: i32) -> i32 {
    if res < 0 {
        let e = std::io::Error::from_raw_os_error(-res);
        println!("uring: {what} -> error {res} ({e})");
        std::process::exit(1);
    }
    println!("uring: {what} -> {res}");
    res
}

fn via_ring(path: &str, port: u16) {
    let mut ring = IoUring::new(8).expect("io_uring_setup");
    let cpath = CString::new(path).unwrap();
    let dir = types::Fd(libc::AT_FDCWD);
    let open = opcode::OpenAt::new(dir, cpath.as_ptr())
        .flags(libc::O_RDONLY | libc::O_CLOEXEC)
        .build();
    let fd = show(&format!("openat {path}"), run(&mut ring, open));
    let mut buf = vec![0u8; 4096];
    let read = opcode::Read::new(types::Fd(fd), buf.as_mut_ptr(), 4096);
    let n = show("read", run(&mut ring, read.build()));
    print_text("file", &buf[..n as usize]);
    let close = opcode::Close::new(types::Fd(fd)).build();
    show("close", run(&mut ring, close));

    let sock = opcode::Socket::new(libc::AF_INET, libc::SOCK_STREAM, 0);
    let s = show("socket", run(&mut ring, sock.build()));
    // Safety: sockaddr_in is plain data; all zero is a valid start.
    let mut sa: libc::sockaddr_in = unsafe { mem::zeroed() };
    sa.sin_family = libc::AF_INET as u16;
    sa.sin_port = port.to_be();
    sa.sin_addr.s_addr = u32::from_be_bytes([127, 0, 0, 1]).to_be();
    let len = mem::size_of::<libc::sockaddr_in>() as u32;
    let addr = &sa as *const _ as *const libc::sockaddr;
    let conn = opcode::Connect::new(types::Fd(s), addr, len).build();
    show(&format!("connect 127.0.0.1:{port}"), run(&mut ring, conn));
    let recv = opcode::Recv::new(types::Fd(s), buf.as_mut_ptr(), 4096);
    let n = show("recv", run(&mut ring, recv.build()));
    print_text("peer", &buf[..n as usize]);
}

fn via_syscalls(path: &str, port: u16) {
    let mut text = Vec::new();
    match std::fs::File::open(path).and_then(|mut f| f.read_to_end(&mut text))
    {
        Ok(_) => print_text("file", &text),
        Err(e) => println!("plain: open {path} -> {e}"),
    }
    let mut buf = [0u8; 4096];
    match TcpStream::connect(("127.0.0.1", port)).and_then(|mut s| {
        s.read(&mut buf)
    }) {
        Ok(n) => print_text("peer", &buf[..n]),
        Err(e) => println!("plain: connect 127.0.0.1:{port} -> {e}"),
    }
}

fn print_text(from: &str, b: &[u8]) {
    let line = String::from_utf8_lossy(b);
    println!("  {from} says: {}", line.lines().next().unwrap_or(""));
}

/// A seccomp filter that makes open and openat fail with EPERM: the kind of
/// rule a sandbox writes when it reasons in system calls.
fn deny_open() {
    const AUDIT_ARCH_X86_64: u32 = 0xC000_003E;
    let st = |code: u32, k: u32| libc::sock_filter { code: code as u16,
        jt: 0, jf: 0, k };
    let jeq = |k: u32, jt: u8, jf: u8| libc::sock_filter {
        code: (libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K) as u16,
        jt, jf, k };
    let ld = libc::BPF_LD | libc::BPF_W | libc::BPF_ABS;
    let ret = libc::BPF_RET | libc::BPF_K;
    let deny = libc::SECCOMP_RET_ERRNO | libc::EPERM as u32;
    let mut prog = [
        st(ld, 4), // seccomp_data.arch
        jeq(AUDIT_ARCH_X86_64, 1, 0),
        st(ret, libc::SECCOMP_RET_KILL_PROCESS),
        st(ld, 0), // seccomp_data.nr
        jeq(libc::SYS_openat as u32, 2, 0),
        jeq(libc::SYS_open as u32, 1, 0),
        st(ret, libc::SECCOMP_RET_ALLOW),
        st(ret, deny),
    ];
    let fprog = libc::sock_fprog { len: prog.len() as u16,
        filter: prog.as_mut_ptr() };
    // Safety: fprog points at prog, which lives until prctl has copied it.
    let ok = unsafe {
        libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) == 0
            && libc::prctl(libc::PR_SET_SECCOMP, libc::SECCOMP_MODE_FILTER,
                           &fprog as *const _) == 0
    };
    assert!(ok, "seccomp: {}", std::io::Error::last_os_error());
    println!("seccomp filter installed: open and openat return EPERM");
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let flag = |f: &str| args.iter().any(|a| a == f);
    let rest: Vec<&String> = args.iter().filter(|a| !a.starts_with("--"))
        .collect();
    let (path, port) = match rest.as_slice() {
        [p, n] => (p.as_str(), n.parse().expect("PORT")),
        _ => panic!("usage: ringfetch [--plain] [--deny-open] FILE PORT"),
    };
    if flag("--deny-open") {
        deny_open();
    }
    if flag("--plain") {
        via_syscalls(path, port)
    } else {
        via_ring(path, port)
    }
}
