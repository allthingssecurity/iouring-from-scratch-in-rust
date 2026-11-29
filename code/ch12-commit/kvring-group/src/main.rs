//! kvring with an append-only file and group commit: every write command
//! is on disk before its reply, but SETs from many clients share one write
//! and one sync. The network side is still a thread per client.
//! Usage: kvring-group [--sync fsync|fdatasync|odsync|rwf-dsync|none|syscalls]
//!                     [--prealloc MB] [ADDR] [FILE]
//! (defaults: fdatasync, no preallocation, 127.0.0.1:6392, kvring.aof)
mod log;
use kvcore::{parse, Store};
use log::{Log, Sync};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;

struct Db {
    store: Store,
    log: Log,
}

/// Our own command: commits and records so far (for the benchmarks).
fn is_stats(cmd: &kvcore::Command) -> bool {
    cmd.first().is_some_and(|c| c.eq_ignore_ascii_case(b"AOFSTATS"))
}

fn serve(mut sock: TcpStream, db: Arc<Db>) -> std::io::Result<()> {
    sock.set_nodelay(true)?;
    let mut buf = vec![0u8; 16 * 1024];
    let mut have = 0;
    let mut out = Vec::new();
    loop {
        if have == buf.len() {
            buf.resize(buf.len() * 2, 0);
        }
        let n = sock.read(&mut buf[have..])?;
        if n == 0 {
            return Ok(());
        }
        have += n;
        let mut used = 0;
        // The log's order must be the order commands ran in, so both
        // happen under the log's lock. It is not held during a commit.
        let mut st = db.log.state.lock().unwrap();
        loop {
            let (cmd, len) = match parse(&buf[used..have]) {
                Ok(Some(c)) => c,
                Ok(None) => break,
                Err(e) => {
                    drop(st);
                    sock.write_all(format!("-ERR {e}\r\n").as_bytes())?;
                    return Ok(());
                }
            };
            if is_stats(&cmd) {
                let s = format!("+commits {} records {}\r\n",
                                st.commits, st.appended);
                out.extend_from_slice(s.as_bytes());
            } else if db.store.execute(&cmd, &mut out) {
                db.log.append(&mut st, &buf[used..used + len]);
            }
            used += len;
        }
        // Reply only when everything this client could have seen is on
        // disk: its own writes and any other client's before them.
        let need = st.appended;
        drop(db.log.wait_durable(st, need));
        buf.copy_within(used..have, 0);
        have -= used;
        sock.write_all(&out)?;
        out.clear();
    }
}

fn main() -> std::io::Result<()> {
    let (mut sync, mut prealloc, mut rest) = (Sync::Fdatasync, 0, vec![]);
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--sync" => sync = match args.next().as_deref() {
                Some("fsync") => Sync::Fsync,
                Some("fdatasync") => Sync::Fdatasync,
                Some("odsync") => Sync::ODsync,
                Some("rwf-dsync") => Sync::RwfDsync,
                Some("none") => Sync::Never,
                Some("syscalls") => Sync::Syscalls,
                _ => panic!("unknown --sync"),
            },
            "--prealloc" => prealloc = args.next().unwrap().parse().unwrap(),
            _ => rest.push(a),
        }
    }
    let addr = rest.first().cloned().unwrap_or("127.0.0.1:6392".into());
    let path = rest.get(1).cloned().unwrap_or("kvring.aof".into());
    let (log, old) = Log::open(&path, sync, prealloc)?;
    // Replay: run every complete command; stop at a torn one or zeros.
    let store = Store::default();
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
    eprintln!("log: replayed {count} commands");
    let listener = TcpListener::bind(&addr)?;
    eprintln!("kvring-group listening on {addr}, log {path}");
    let db = Arc::new(Db { store, log });
    for sock in listener.incoming() {
        let (sock, db) = (sock?, db.clone());
        std::thread::spawn(move || serve(sock, db));
    }
    Ok(())
}
