//! kvsuper: start N kvring workers and keep them running. One ring waits
//! for the children (IORING_OP_WAITID), for restart delays and a shutdown
//! deadline (IORING_OP_TIMEOUT), and for commands on a TCP port whose
//! socket is created, bound and listening through SQEs as well. There is no
//! signal handler, no signalfd and no wait() call.
//! Usage: kvsuper WORKER_BINARY N BASE_PORT CONTROL_PORT
use io_uring::squeue::{Entry, Flags};
use io_uring::types::{DestinationSlot, Fd, Fixed, Timespec};
use io_uring::{opcode, IoUring};
use std::{env, io, mem::size_of, process::Command, ptr::null_mut};

// user_data = kind << 32 | worker index
const WAIT: u64 = 1;
const RESTART: u64 = 2;
const DEADLINE: u64 = 3;
const SETUP: u64 = 4;
const ACCEPT: u64 = 5;
const RECV: u64 = 6;
const REPLY: u64 = 7;
const CLOSE: u64 = 8;

struct Worker {
    addr: String,
    pid: u32,
    alive: bool,
    restarts: u32,
    info: Box<libc::siginfo_t>, // filled in by the kernel when it exits
}

// Everything an SQE points at lives here, and main keeps Sup in one place
// until the process exits.
struct Sup {
    ring: IoUring,
    bin: String,
    workers: Vec<Worker>,
    stopping: bool,
    backoff: Timespec,
    deadline: Timespec,
    ctl_addr: libc::sockaddr_in,
    one: i32,
    conn: i32,
    replying: bool, // a reply is queued or in flight; don't exit yet
    buf: Vec<u8>,
    reply: Vec<u8>,
}

impl Sup {
    fn push(&mut self, e: Entry, kind: u64, i: usize) {
        let e = e.user_data(kind << 32 | i as u64);
        // Safety: pointers in our SQEs refer to fields of self (or boxes
        // it owns), which live until the process exits.
        unsafe { self.ring.submission().push(&e).expect("SQ full") };
    }

    fn spawn(&mut self, i: usize) -> io::Result<()> {
        let child = Command::new(&self.bin).arg(&self.workers[i].addr)
            .spawn()?;
        // Dropping a Child neither kills nor reaps it; WAITID will reap.
        let w = &mut self.workers[i];
        (w.pid, w.alive) = (child.id(), true);
        println!("worker {i} started: pid {} on {}", w.pid, w.addr);
        let info = &*w.info as *const libc::siginfo_t;
        let wait = opcode::WaitId::new(libc::P_PID, w.pid, libc::WEXITED)
            .infop(info).build();
        self.push(wait, WAIT, i);
        Ok(())
    }

    fn exited(&mut self, i: usize, res: i32) {
        let w = &mut self.workers[i];
        w.alive = false;
        // Safety: the kernel filled in the siginfo before posting the CQE.
        let (code, st) = unsafe { (w.info.si_code, w.info.si_status()) };
        let how = match code {
            libc::CLD_EXITED => format!("exited with status {st}"),
            libc::CLD_KILLED => format!("was killed by signal {st}"),
            _ => format!("ended, waitid result {res}, si_code {code}"),
        };
        println!("worker {i} (pid {}) {how}", w.pid);
        if !self.stopping {
            w.restarts += 1;
            let t = opcode::Timeout::new(&self.backoff).build();
            self.push(t, RESTART, i);
        }
    }

    fn signal_all(&self, sig: i32) {
        for w in self.workers.iter().filter(|w| w.alive) {
            unsafe { libc::kill(w.pid as i32, sig) };
        }
    }

    fn command(&mut self, n: usize) {
        let cmd = String::from_utf8_lossy(&self.buf[..n]).trim().to_string();
        self.reply.clear();
        match cmd.as_str() {
            "status" => {
                for (i, w) in self.workers.iter().enumerate() {
                    let state = if w.alive { "up" } else { "down" };
                    self.reply.extend(format!(
                        "worker {i} pid {} {} {state}, restarts {}\n",
                        w.pid, w.addr, w.restarts).bytes());
                }
            }
            "stop" => {
                self.stopping = true;
                self.reply.extend(b"stopping\n");
                self.signal_all(libc::SIGTERM);
                let t = opcode::Timeout::new(&self.deadline).build();
                self.push(t, DEADLINE, 0);
            }
            _ => self.reply.extend(b"commands: status, stop\n"),
        }
        let (p, len) = (self.reply.as_ptr(), self.reply.len() as u32);
        let send = opcode::Send::new(Fd(self.conn), p, len).build();
        self.replying = true;
        self.push(send.flags(Flags::IO_LINK), REPLY, 0);
        self.push(opcode::Close::new(Fd(self.conn)).build(), CLOSE, 0);
    }

    fn accept(&mut self) {
        let a = opcode::Accept::new(Fixed(0), null_mut(), null_mut());
        self.push(a.build(), ACCEPT, 0);
    }

    // socket, SO_REUSEADDR, bind, listen, accept: one linked chain. The
    // socket goes into slot 0 of the ring's file table, so the later SQEs
    // can name it before it exists.
    fn listen(&mut self) {
        let slot = DestinationSlot::try_from_slot_target(0).unwrap();
        let sock = opcode::Socket::new(libc::AF_INET, libc::SOCK_STREAM, 0)
            .file_index(Some(slot)).build();
        let reuse = opcode::SetSockOpt::new(Fixed(0), libc::SOL_SOCKET as u32,
            libc::SO_REUSEADDR as u32, &self.one as *const i32 as *const _, 4)
            .build();
        let sa = &self.ctl_addr as *const libc::sockaddr_in as *const _;
        let len = size_of::<libc::sockaddr_in>() as u32;
        let bind = opcode::Bind::new(Fixed(0), sa, len).build();
        let listen = opcode::Listen::new(Fixed(0), 16).build();
        for (i, e) in [sock, reuse, bind, listen].into_iter().enumerate() {
            self.push(e.flags(Flags::IO_LINK), SETUP, i);
        }
        self.accept();
    }
}

fn main() -> io::Result<()> {
    let a: Vec<String> = env::args().collect();
    let n: usize = a[2].parse().unwrap();
    let base: u16 = a[3].parse().unwrap();
    let ctl: u16 = a[4].parse().unwrap();
    let ring = IoUring::new(32)?;
    ring.submitter().register_files_sparse(1)?;
    let mut ctl_addr: libc::sockaddr_in = unsafe { std::mem::zeroed() };
    ctl_addr.sin_family = libc::AF_INET as u16;
    ctl_addr.sin_port = ctl.to_be();
    ctl_addr.sin_addr.s_addr = u32::from_be_bytes([127, 0, 0, 1]).to_be();
    let workers = (0..n).map(|i| Worker {
        addr: format!("127.0.0.1:{}", base + i as u16), pid: 0, alive: false,
        restarts: 0, info: Box::new(unsafe { std::mem::zeroed() }),
    }).collect();
    let mut s = Sup {
        ring, bin: a[1].clone(), workers, stopping: false,
        backoff: Timespec::new().nsec(500_000_000),
        deadline: Timespec::new().sec(2),
        ctl_addr, one: 1, conn: -1, replying: false, buf: vec![0; 512],
        reply: Vec::new(),
    };
    s.listen();
    for i in 0..n {
        s.spawn(i)?;
    }
    println!("kvsuper: control port {ctl}");
    loop {
        s.ring.submit_and_wait(1)?;
        loop {
            let c = s.ring.completion().next(); // borrow ends here
            let Some(c) = c else { break };
            let (u, res) = (c.user_data(), c.result());
            let (kind, i) = (u >> 32, u as u32 as usize);
            match kind {
                WAIT => s.exited(i, res),
                RESTART if !s.stopping => s.spawn(i)?,
                DEADLINE => {
                    println!("deadline passed: SIGKILL to the rest");
                    s.signal_all(libc::SIGKILL);
                }
                SETUP | ACCEPT if res < 0 => {
                    let e = io::Error::from_raw_os_error(-res);
                    eprintln!("control socket step {kind}/{i}: {e}");
                    s.signal_all(libc::SIGKILL); // leave no orphans behind
                    return Err(e);
                }
                ACCEPT => {
                    s.conn = res;
                    let (p, len) = (s.buf.as_mut_ptr(), s.buf.len() as u32);
                    s.push(opcode::Recv::new(Fd(res), p, len).build(), RECV, 0);
                }
                RECV => s.command(res.max(0) as usize),
                REPLY if res < 0 => {
                    let e = io::Error::from_raw_os_error(-res);
                    eprintln!("control reply: {e}");
                }
                CLOSE => {
                    // A failed SEND cancels the linked CLOSE: close it anyway.
                    if res < 0 {
                        unsafe { libc::close(s.conn) };
                    }
                    s.replying = false;
                    if !s.stopping {
                        s.accept();
                    }
                }
                _ => {}
            }
        }
        // The children's exits can be reaped before the reply to "stop" has
        // even been submitted (section 13.3), so wait for the reply too.
        let all_gone = s.workers.iter().all(|w| !w.alive);
        if s.stopping && all_gone && !s.replying {
            // The ring closes slot 0 only when it is torn down, after we
            // exit; close the listener now so a restart can bind the port.
            s.push(opcode::Close::new(Fixed(0)).build(), CLOSE, 1);
            s.ring.submit_and_wait(1)?;
            println!("all workers gone, kvsuper exits");
            return Ok(());
        }
    }
}
