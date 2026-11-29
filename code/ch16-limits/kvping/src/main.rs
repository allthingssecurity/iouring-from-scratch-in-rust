//! A closed-loop client for low concurrency: N connections, each sends one
//! GET, waits for the whole reply, sends the next. Prints requests per
//! second and the round-trip time percentiles in microseconds, which
//! redis-benchmark rounds too coarsely for one connection.
//! Usage: kvping PORT CONNS SECS
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

const GET: &[u8] = b"*2\r\n$3\r\nGET\r\n$1\r\nk\r\n";
const REPLY: &[u8] = b"$1\r\nv\r\n"; // after SET k v

fn client(port: u16, secs: u64) -> Vec<u32> {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_nodelay(true).unwrap();
    let mut buf = [0u8; 64];
    let mut rtts = Vec::with_capacity(1 << 20);
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        let t = Instant::now();
        s.write_all(GET).unwrap();
        let mut got = 0;
        while got < REPLY.len() {
            let n = s.read(&mut buf[got..]).unwrap();
            assert!(n > 0, "server closed");
            got += n;
        }
        assert_eq!(&buf[..got], REPLY);
        rtts.push(t.elapsed().as_nanos() as u32);
    }
    rtts
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (port, conns, secs): (u16, usize, u64) =
        (a[1].parse().unwrap(), a[2].parse().unwrap(), a[3].parse().unwrap());
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.write_all(b"*3\r\n$3\r\nSET\r\n$1\r\nk\r\n$1\r\nv\r\n").unwrap();
    s.read(&mut [0u8; 16]).unwrap(); // +OK
    let threads: Vec<_> = (0..conns)
        .map(|_| std::thread::spawn(move || client(port, secs)))
        .collect();
    let mut all: Vec<u32> = threads.into_iter()
        .flat_map(|t| t.join().unwrap()).collect();
    all.sort_unstable();
    let pct = |p: f64| all[((all.len() - 1) as f64 * p) as usize] as f64 / 1e3;
    println!("{:>8.0} req/s  p50 {:>5.1} us  p99 {:>5.1} us  p99.9 {:>6.1} us",
             all.len() as f64 / secs as f64, pct(0.5), pct(0.99), pct(0.999));
}
