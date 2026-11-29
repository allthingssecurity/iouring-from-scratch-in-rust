//! kvring's final shape: chapter 11's runtime (one ring per thread, one
//! task per client, provided buffers) with chapter 12's group commit on
//! each thread's own ring. Each thread owns a shard of the keys and a log
//! of its own; a command for another thread's key travels there and back
//! (mailbox.rs), so a key is only ever touched, and logged, by its owner.
//! Usage: kvring-final [ADDR] [FILE] [-t THREADS] [--pin] [--sync none]
//!                     [--prealloc MB] [--wait-all] [--defer]
//!   (defaults 127.0.0.1:6405, kvring-final.aof, 1 thread, fdatasync,
//!   64 MiB). Thread i logs to FILE.i; restart with the same -t.
//!   --wait-all  every reply waits for all earlier writes (chapter 12's
//!               rule) instead of only for the keys it read
mod log;
mod mailbox;
use kvcore::{parse, Command, Store};
use log::{Log, COMMITS, RECORDS};
use mailbox::{Hop, Mailbox, Msg};
use std::rc::Rc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;
use uringrt::net::{TcpListener, TcpStream};

/// What one thread owns.
struct Db {
    me: usize,
    store: Store,
    log: Log,
    wait_all: bool,
    mail: Arc<Vec<Mailbox>>, // one per thread
}

fn name_is(cmd: &Command, name: &[u8]) -> bool {
    cmd.first().is_some_and(|c| c.eq_ignore_ascii_case(name))
}

fn owner(key: &[u8], n: usize) -> usize {
    // FNV-1a, as kvring-rt's shards (chapter 11).
    let h = key.iter().fold(0xcbf29ce484222325u64, |h, &b| {
        (h ^ b as u64).wrapping_mul(0x100000001b3)
    });
    (h % n as u64) as usize
}

/// The keys a command names (SET's value is not a key; CONFIG GET's
/// arguments are not keys either).
fn keys(cmd: &Command) -> &[Vec<u8>] {
    let keyed = [&b"GET"[..], b"DEL", b"INCR", b"MGET", b"EXISTS"];
    match cmd.len() {
        0 | 1 => &[],
        _ if name_is(cmd, b"SET") => &cmd[1..2],
        _ if keyed.iter().any(|k| name_is(cmd, k)) => &cmd[1..],
        _ => &[],
    }
}

/// Run one command on this thread's shard; return the record its reply
/// must wait for (0: none).
fn run_here(db: &Db, cmd: &Command, raw: &[u8], out: &mut Vec<u8>) -> u64 {
    if name_is(cmd, b"AOFSTATS") {
        let (c, r) = (COMMITS.load(Relaxed), RECORDS.load(Relaxed));
        out.extend_from_slice(format!("+commits {c} records {r}\r\n")
            .as_bytes());
        return 0;
    }
    if db.store.execute(cmd, out) {
        return db.log.append(raw, keys(cmd));
    }
    if db.wait_all {
        db.log.appended()
    } else if name_is(cmd, b"GET") || name_is(cmd, b"MGET") {
        db.log.need_for(keys(cmd))
    } else if name_is(cmd, b"PING") {
        0
    } else {
        db.log.appended() // anything else: be safe
    }
}

/// Run every complete command in `input`, in order; a command for another
/// thread's key waits for its reply before the next one runs. Returns the
/// bytes used and the local record the replies must wait for.
async fn run(db: &Db, input: &[u8], out: &mut Vec<u8>)
    -> Result<(usize, u64), &'static str> {
    let (mut used, mut need, n) = (0, 0, db.mail.len());
    while let Some((cmd, len)) = parse(&input[used..])? {
        let raw = &input[used..used + len];
        used += len;
        let ks = keys(&cmd);
        let to = ks.first().map_or(db.me, |k| owner(k, n));
        if ks.iter().any(|k| owner(k, n) != to)
            || (n > 1 && (name_is(&cmd, b"DBSIZE")
                          || name_is(&cmd, b"FLUSHALL"))) {
            out.extend_from_slice(b"-CROSSSLOT Keys in request don't hash \
                to the same shard\r\n");
        } else if to == db.me {
            need = need.max(run_here(db, &cmd, raw, out));
        } else {
            let h = Box::new(Hop { from: db.me, id: mailbox::ticket(), cmd,
                raw: raw.to_vec(), out: Vec::new(), waker: None });
            let h = mailbox::hop(&db.mail[to], h).await;
            out.extend_from_slice(&h.out);
        }
    }
    Ok((used, need))
}

/// One client: receive, run, wait for the log if we must, send, repeat.
async fn serve(s: TcpStream, db: Rc<Db>) {
    let mut pending = Vec::new(); // a command cut in half
    let mut out = Vec::new();
    loop {
        let Ok(buf) = s.recv_select().await else { break };
        if buf.is_empty() {
            break; // the client closed
        }
        let r = if pending.is_empty() {
            let r = run(&db, &buf, &mut out).await;
            r.map(|(n, need)| { pending.extend_from_slice(&buf[n..]); need })
        } else {
            pending.extend_from_slice(&buf);
            let input = std::mem::take(&mut pending);
            let r = run(&db, &input, &mut out).await;
            r.map(|(n, need)| { pending.extend_from_slice(&input[n..]); need })
        };
        drop(buf); // back to the ring before we wait
        let Ok(need) = r else { break };
        // Other clients keep being served while this one waits.
        db.log.durable(need).await;
        let (r, o) = s.send_all(out).await;
        out = o;
        out.clear();
        if r.is_err() {
            break;
        }
    }
}

/// Commands from other threads for our keys, and replies to our hops.
async fn postman(db: Rc<Db>) {
    loop {
        for m in db.mail[db.me].recv().await {
            match m {
                Msg::Done(h) => mailbox::arrived(h),
                Msg::Run(mut h) => {
                    let db = db.clone();
                    uringrt::spawn(async move {
                        let mut out = std::mem::take(&mut h.out);
                        let need = run_here(&db, &h.cmd, &h.raw, &mut out);
                        db.log.durable(need).await;
                        h.out = out;
                        db.mail[h.from].send(Msg::Done(h));
                    });
                }
            }
        }
    }
}

async fn acceptor(l: Rc<TcpListener>, db: Rc<Db>) {
    loop {
        match l.accept().await {
            Ok(s) => uringrt::spawn(serve(s, db.clone())),
            Err(e) => eprintln!("accept: {e}"),
        }
    }
}

/// Open thread `me`'s log and replay it into a new shard.
fn open(path: &str, me: usize, wait_all: bool, mail: Arc<Vec<Mailbox>>)
    -> Db {
    let sync = kvnet::opt("--sync").as_deref() != Some("none");
    let mb = kvnet::opt("--prealloc").map_or(64, |m| m.parse().unwrap());
    let path = format!("{path}.{me}");
    let (log, old) = Log::open(&path, sync, mb).expect("log");
    let store = Store::default();
    // Replay: run every complete command; stop at a torn one or zeros.
    let (mut pos, mut count, mut sink) = (0, 0, Vec::new());
    while let Ok(Some((cmd, len))) = parse(&old[pos..]) {
        if cmd.is_empty() {
            break;
        }
        store.execute(&cmd, &mut sink);
        sink.clear();
        pos += len;
        count += 1;
    }
    log.set_end(pos as u64);
    eprintln!("thread {me}: log {path}, {count} replayed, sync: {sync}");
    Db { me, store, log, wait_all, mail }
}

fn main() {
    let addr = kvnet::addr("127.0.0.1:6405");
    let path = std::env::args().skip(1)
        .find(|a| a.ends_with(".aof") || a.contains('/'))
        .unwrap_or("kvring-final.aof".into());
    let n: usize = kvnet::opt("-t").map_or(1, |t| t.parse().unwrap());
    let wait_all = kvnet::has("--wait-all");
    let mail = Arc::new((0..n).map(|_| Mailbox::new()).collect::<Vec<_>>());
    eprintln!("kvring-final on {addr}, {n} threads, wait-all: {wait_all}");
    let mut cfg = uringrt::Config::default();
    cfg.defer_taskrun = kvnet::has("--defer"); // COOP_TASKRUN (chapter 11)
    uringrt::start(n, kvnet::has("--pin"), cfg, move |me| {
        let db = Rc::new(open(&path, me, wait_all, mail.clone()));
        let addr = addr.clone();
        async move {
            let l = Rc::new(TcpListener::bind(&addr).expect("bind"));
            uringrt::spawn(postman(db.clone()));
            for _ in 1..64 {
                uringrt::spawn(acceptor(l.clone(), db.clone()));
            }
            acceptor(l, db).await
        }
    });
}
