//! kvring v0: one thread per client, blocking read() and write(). This is
//! the design the rest of the book improves on, and the baseline every
//! io_uring variant is measured against.
//! Usage: kvring-threads [ADDR]   (default 127.0.0.1:6390)
use kvcore::{parse, Store};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;

fn serve(mut sock: TcpStream, store: Arc<Store>) -> std::io::Result<()> {
    sock.set_nodelay(true)?;
    let mut buf = vec![0u8; 16 * 1024];
    let mut have = 0; // bytes in buf not yet parsed
    let mut out = Vec::new();
    loop {
        if have == buf.len() {
            buf.resize(buf.len() * 2, 0); // a value bigger than the buffer
        }
        let n = sock.read(&mut buf[have..])?;
        if n == 0 {
            return Ok(()); // client closed
        }
        have += n;
        // A client may pipeline many commands in one read: run them all,
        // then send all the replies with one write.
        let mut used = 0;
        loop {
            match parse(&buf[used..have]) {
                Ok(Some((cmd, len))) => {
                    store.execute(&cmd, &mut out);
                    used += len;
                }
                Ok(None) => break,
                Err(e) => {
                    sock.write_all(format!("-ERR {e}\r\n").as_bytes())?;
                    return Ok(());
                }
            }
        }
        buf.copy_within(used..have, 0);
        have -= used;
        sock.write_all(&out)?;
        out.clear();
    }
}

fn main() -> std::io::Result<()> {
    let addr = std::env::args().nth(1).unwrap_or("127.0.0.1:6390".into());
    let listener = TcpListener::bind(&addr)?;
    eprintln!("kvring-threads listening on {addr}");
    let store = Arc::new(Store::default());
    for sock in listener.incoming() {
        let (sock, store) = (sock?, store.clone());
        std::thread::spawn(move || serve(sock, store));
    }
    Ok(())
}
