//! kvring on chapter 11's runtime: thread per core, one ring per thread,
//! one task per client, written as plain sequential async code. The store
//! is cut into one shard per thread; a key's hash picks its shard.
//! Usage: kvring-rt [ADDR] [-t THREADS] [--no-pin] [--acceptors N]
//!                  [--bufs N] [--defer]
//!   (defaults 0.0.0.0:6398, 2 threads, 64 accepts in flight per thread)
use kvcore::{Command, Store};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use uringrt::net::{TcpListener, TcpStream};

struct Shards(Vec<Store>);

impl Shards {
    fn of(&self, key: &[u8]) -> &Store {
        // FNV-1a: cheap, and good enough to spread redis-benchmark's keys.
        let h = key.iter().fold(0xcbf29ce484222325u64, |h, &b| {
            (h ^ b as u64).wrapping_mul(0x100000001b3)
        });
        &self.0[(h % self.0.len() as u64) as usize]
    }

    /// One-key commands go to the key's shard; the few that name several
    /// keys, or none, are split up or asked of every shard.
    fn execute(&self, cmd: &Command, out: &mut Vec<u8>) {
        let name = cmd[0].to_ascii_uppercase();
        let each = |c: &[u8], keys: &[Vec<u8>]| -> i64 {
            keys.iter().map(|k| int(self.of(k), &[c.to_vec(), k.clone()])).sum()
        };
        let reply = |out: &mut Vec<u8>, s: String| {
            out.extend_from_slice(s.as_bytes())
        };
        match name.as_slice() {
            b"MGET" => {
                reply(out, format!("*{}\r\n", cmd.len() - 1));
                for k in &cmd[1..] {
                    let get = vec![b"GET".to_vec(), k.clone()];
                    self.of(k).execute(&get, out);
                }
            }
            b"DEL" if cmd.len() > 2 => {
                reply(out, format!(":{}\r\n", each(b"DEL", &cmd[1..])))
            }
            b"DBSIZE" => {
                let n: i64 = self.0.iter().map(|s| int(s, cmd)).sum();
                reply(out, format!(":{n}\r\n"))
            }
            b"FLUSHALL" => {
                self.0.iter().for_each(|s| {
                    s.execute(cmd, &mut Vec::new());
                });
                reply(out, "+OK\r\n".into())
            }
            _ if cmd.len() >= 2 => {
                self.of(&cmd[1]).execute(cmd, out);
            }
            _ => {
                self.0[0].execute(cmd, out);
            }
        }
    }
}

/// Run `cmd` on one shard and read its integer reply (0 if it has none).
fn int(s: &Store, cmd: &[Vec<u8>]) -> i64 {
    let mut r = Vec::new();
    s.execute(&cmd.to_vec(), &mut r);
    std::str::from_utf8(&r[1..r.len() - 2]).ok()
        .and_then(|t| t.parse().ok()).unwrap_or(0)
}

thread_local! {
    static OPEN: Cell<usize> = const { Cell::new(0) };
}

/// One client, as straight-line code: receive, run, send, repeat.
async fn serve(s: TcpStream, shards: Arc<Shards>) {
    OPEN.with(|o| o.set(o.get() + 1));
    let mut pending = Vec::new(); // a command cut in half
    let mut out = Vec::new();
    let exec = |cmd: &Command, out: &mut Vec<u8>| shards.execute(cmd, out);
    loop {
        let Ok(buf) = s.recv_select().await else { break };
        if buf.is_empty() {
            break; // the client closed
        }
        let used = if pending.is_empty() {
            let r = kvnet::execute_all(&buf, &mut out, exec);
            r.map(|n| pending.extend_from_slice(&buf[n..]))
        } else {
            pending.extend_from_slice(&buf);
            let r = kvnet::execute_all(&pending, &mut out, exec);
            r.map(|n| drop(pending.drain(..n)))
        };
        drop(buf); // back to the ring before we wait on the send
        if used.is_err() {
            break;
        }
        let (r, o) = s.send_all(out).await;
        out = o;
        out.clear();
        if r.is_err() {
            break;
        }
    }
    if OPEN.with(|o| { o.set(o.get() - 1); o.get() }) == 0 {
        eprintln!("{:?}", uringrt::stats());
    }
}

/// Take new clients for ever. Each call to accept() is one operation, so
/// one loop takes at most one client per turn of the event loop.
async fn acceptor(l: Rc<TcpListener>, shards: Arc<Shards>) {
    loop {
        match l.accept().await {
            Ok(s) => uringrt::spawn(serve(s, shards.clone())),
            Err(e) => eprintln!("accept: {e}"),
        }
    }
}

fn main() {
    let addr = kvnet::addr("0.0.0.0:6398");
    let n: usize = kvnet::opt("-t").map_or(2, |t| t.parse().unwrap());
    let pin = !kvnet::has("--no-pin");
    // Accepts in flight per thread: with one, 2,500 clients arriving at
    // once wait up to seconds to be accepted (section 11.8).
    let acc: usize =
        kvnet::opt("--acceptors").map_or(64, |a| a.parse().unwrap());
    let shards = Arc::new(Shards((0..n).map(|_| Store::default()).collect()));
    eprintln!("kvring-rt listening on {addr}, {n} threads, pinned: {pin}");
    let mut cfg = uringrt::Config::default();
    if let Some(b) = kvnet::opt("--bufs") {
        cfg.nbufs = b.parse().unwrap(); // provided buffers per thread
    }
    // DEFER_TASKRUN gave a p99 four times worse at 5,000 clients
    // (section 11.8), so kvring-rt asks for COOP_TASKRUN unless told.
    cfg.defer_taskrun = kvnet::has("--defer");
    uringrt::start(n, pin, cfg, move |_| {
        let (addr, shards) = (addr.clone(), shards.clone());
        async move {
            let l = Rc::new(TcpListener::bind(&addr).expect("bind"));
            for _ in 1..acc {
                uringrt::spawn(acceptor(l.clone(), shards.clone()));
            }
            acceptor(l, shards).await
        }
    });
}
