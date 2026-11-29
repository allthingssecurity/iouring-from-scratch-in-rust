//! kvring with an append-only file (AOF), like Redis's `appendonly yes` with
//! `appendfsync always`: every command that changes data is appended to a
//! log and is on disk before its client gets the reply. The network side is
//! kvring v0, a thread per client; the log is one linked write + fsync per
//! command, one at a time (chapter 12 makes them share).
//! Usage: kvring-aof [ADDR] [FILE]   (default 127.0.0.1:6391 kvring.aof)
mod aof;
use aof::Aof;
use kvcore::{parse, Store};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

struct Db {
    store: Store,
    // Held while a command runs and, for a write, until its record is on
    // disk, so no client can read a value that a crash would take away.
    aof: Mutex<Aof>,
}

/// Our own command: how many syncs the log has done (for the benchmarks).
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
        loop {
            let (cmd, len) = match parse(&buf[used..have]) {
                Ok(Some(c)) => c,
                Ok(None) => break,
                Err(e) => {
                    sock.write_all(format!("-ERR {e}\r\n").as_bytes())?;
                    return Ok(());
                }
            };
            let stats = is_stats(&cmd);
            let mut aof = db.aof.lock().unwrap();
            if stats {
                let s = format!("+syncs {}\r\n", aof.syncs);
                out.extend_from_slice(s.as_bytes());
            } else if db.store.execute(&cmd, &mut out) {
                // The log holds the command exactly as the client sent it.
                if let Err(e) = aof.append(&buf[used..used + len]) {
                    // Like Redis with appendfsync always: a failed fsync
                    // means we cannot promise anything, so stop.
                    eprintln!("AOF write failed: {e}; exiting");
                    std::process::exit(1);
                }
            }
            drop(aof);
            used += len;
        }
        buf.copy_within(used..have, 0);
        have -= used;
        sock.write_all(&out)?;
        out.clear();
    }
}

/// Run every complete command in the old log; cut off a torn last one.
fn replay(store: &Store, aof: &mut Aof, old: &[u8]) -> std::io::Result<()> {
    let (mut pos, mut count, mut sink) = (0, 0, Vec::new());
    while let Ok(Some((cmd, len))) = parse(&old[pos..]) {
        store.execute(&cmd, &mut sink);
        sink.clear();
        pos += len;
        count += 1;
    }
    if pos < old.len() {
        eprintln!("AOF: cutting {} bytes of a torn record", old.len() - pos);
        aof.truncate(pos as u64)?;
    }
    eprintln!("AOF: replayed {count} commands");
    Ok(())
}

fn main() -> std::io::Result<()> {
    let mut args = std::env::args().skip(1);
    let addr = args.next().unwrap_or("127.0.0.1:6391".into());
    let path = args.next().unwrap_or("kvring.aof".into());
    let (mut aof, old) = Aof::open(&path)?;
    let store = Store::default();
    replay(&store, &mut aof, &old)?;
    let listener = TcpListener::bind(&addr)?;
    eprintln!("kvring-aof listening on {addr}, log {path}");
    let db = Arc::new(Db { store, aof: Mutex::new(aof) });
    for sock in listener.incoming() {
        let (sock, db) = (sock?, db.clone());
        std::thread::spawn(move || serve(sock, db));
    }
    Ok(())
}
