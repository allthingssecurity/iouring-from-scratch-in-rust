//! The socket set-up every kvring server variant from chapter 10 on shares:
//! a listening socket that several threads can each open on the same port
//! (SO_REUSEPORT; the kernel spreads new connections over them), with a
//! backlog big enough for 5,000 clients connecting at once.
use std::io;
use std::net::{SocketAddr, TcpListener};
use std::os::fd::{FromRawFd, RawFd};

use kvcore::{parse, Command};

/// Open, bind and listen. `backlog` is capped by net.core.somaxconn.
pub fn listener(addr: &str, backlog: i32) -> io::Result<TcpListener> {
    let sa: SocketAddr = addr.parse().map_err(|_| io::ErrorKind::InvalidInput)?;
    let SocketAddr::V4(v4) = sa else {
        return Err(io::ErrorKind::Unsupported.into());
    };
    // Safety: plain syscalls on a descriptor we own; the sockaddr lives on
    // the stack for the duration of bind().
    unsafe {
        let fd = cvt(libc::socket(
            libc::AF_INET,
            libc::SOCK_STREAM | libc::SOCK_CLOEXEC,
            0,
        ))?;
        let l = TcpListener::from_raw_fd(fd); // closes fd on error paths
        setopt(fd, libc::SOL_SOCKET, libc::SO_REUSEADDR, 1)?;
        setopt(fd, libc::SOL_SOCKET, libc::SO_REUSEPORT, 1)?;
        let sin = libc::sockaddr_in {
            sin_family: libc::AF_INET as u16,
            sin_port: v4.port().to_be(),
            sin_addr: libc::in_addr { s_addr: u32::from(*v4.ip()).to_be() },
            sin_zero: [0; 8],
        };
        let len = std::mem::size_of_val(&sin) as libc::socklen_t;
        cvt(libc::bind(fd, &sin as *const _ as *const libc::sockaddr, len))?;
        cvt(libc::listen(fd, backlog))?;
        Ok(l)
    }
}

/// Turn off Nagle's algorithm: replies are small and must leave at once.
pub fn nodelay(fd: RawFd) -> io::Result<()> {
    setopt(fd, libc::IPPROTO_TCP, libc::TCP_NODELAY, 1)
}

fn setopt(fd: RawFd, level: i32, name: i32, v: i32) -> io::Result<()> {
    let len = std::mem::size_of::<i32>() as libc::socklen_t;
    // Safety: `v` outlives the call; the kernel copies it.
    let r = unsafe {
        libc::setsockopt(fd, level, name, &v as *const i32 as *const _, len)
    };
    cvt(r).map(drop)
}

fn cvt(r: i32) -> io::Result<i32> {
    if r < 0 { Err(io::Error::last_os_error()) } else { Ok(r) }
}

/// Run every complete command at the start of `buf`, appending replies to
/// `out`. Returns how many bytes were used; the rest is a command cut in
/// half by the network, to be kept until more bytes arrive. With
/// pipelining (redis-benchmark -P 16) one call runs 16 commands.
pub fn execute_all(
    buf: &[u8],
    out: &mut Vec<u8>,
    mut exec: impl FnMut(&Command, &mut Vec<u8>),
) -> Result<usize, &'static str> {
    let mut used = 0;
    while let Some((cmd, len)) = parse(&buf[used..])? {
        exec(&cmd, out);
        used += len;
    }
    Ok(used)
}

/// The value after `name` on the command line, e.g. opt("-t") for "-t 2".
pub fn opt(name: &str) -> Option<String> {
    let a: Vec<String> = std::env::args().collect();
    let i = a.iter().position(|f| f == name)?;
    a.get(i + 1).cloned()
}

/// True when `name` (e.g. "--zc") is on the command line.
pub fn has(name: &str) -> bool {
    std::env::args().any(|a| a == name)
}

/// The listening address: the first argument with a ':' in it.
pub fn addr(default: &str) -> String {
    std::env::args()
        .skip(1)
        .find(|a| a.contains(':'))
        .unwrap_or(default.to_string())
}
