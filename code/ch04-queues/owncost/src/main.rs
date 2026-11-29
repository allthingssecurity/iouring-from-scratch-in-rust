//! What the owned-buffer API costs: 4 KiB reads from the page cache,
//! 32 per enter, through rawring directly and through ownring (buffers
//! recycled, or a fresh Vec per read). Interleaved rounds; min/median/max.
use ownring::OwnRing;
use rawring::*;
use std::fs::File;
use std::os::fd::{AsFd, AsRawFd};
use std::time::Instant;
use std::env;

const N: u32 = 320_000;
const BATCH: u32 = 32;
const ROUNDS: usize = 7;
const SIZE: usize = 4096;

fn raw(ring: &mut Ring, f: &File, bufs: &mut [Vec<u8>]) -> f64 {
    let start = Instant::now();
    for _ in 0..N / BATCH {
        for (i, b) in bufs.iter_mut().enumerate() {
            let sqe = ring.next_sqe().expect("SQ full");
            let off = (i * SIZE) as u64;
            prep_rw(sqe, IORING_OP_READ, f.as_raw_fd(), b.as_ptr(),
                SIZE as u32, off, i as u64);
        }
        // Safety: bufs outlive the reads; we reap them all below.
        unsafe { ring.submit_and_wait(BATCH) }.expect("enter");
        while let Some(c) = ring.reap() {
            assert_eq!(c.res, SIZE as i32);
        }
    }
    start.elapsed().as_nanos() as f64 / N as f64
}

fn owned(ring: &mut OwnRing, f: &File, pool: &mut Vec<Vec<u8>>,
    fresh: bool) -> f64 {
    let start = Instant::now();
    for _ in 0..N / BATCH {
        for i in 0..BATCH as usize {
            let buf = match fresh {
                true => Vec::with_capacity(SIZE),
                false => pool.pop().unwrap(),
            };
            let off = (i * SIZE) as u64;
            ring.read(f.as_fd(), buf, off).ok().expect("SQ full");
        }
        ring.submit(BATCH).expect("enter");
        while let Some(d) = ring.next_done() {
            assert_eq!(d.res.unwrap(), SIZE);
            if !fresh {
                pool.push(d.buf); // else the Vec is freed right here
            }
        }
    }
    start.elapsed().as_nanos() as f64 / N as f64
}

fn main() {
    let f = File::open(env::args().nth(1).expect("usage: owncost FILE"))
        .expect("open");
    let mut r = Ring::new(64).expect("rawring");
    let mut o = OwnRing::new(64, 128).expect("ownring");
    let mut bufs = vec![vec![0u8; SIZE]; BATCH as usize];
    // Not vec![Vec::with_capacity(SIZE); n]: clones drop the capacity.
    let mut pool: Vec<Vec<u8>> =
        (0..BATCH).map(|_| Vec::with_capacity(SIZE)).collect();
    let names = ["rawring, fixed buffers", "ownring, recycled Vec",
        "ownring, fresh Vec"];
    let mut res = vec![Vec::new(); 3];
    for _ in 0..ROUNDS {
        res[0].push(raw(&mut r, &f, &mut bufs));
        res[1].push(owned(&mut o, &f, &mut pool, false));
        res[2].push(owned(&mut o, &f, &mut pool, true));
    }
    println!("{:<24} {:>6} {:>7} {:>6}  (ns per 4 KiB read, {ROUNDS} \
        rounds)", "mode", "min", "median", "max");
    for (name, v) in names.iter().zip(res.iter_mut()) {
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!("{:<24} {:>6.0} {:>7.0} {:>6.0}", name, v[0],
            v[ROUNDS / 2], v[ROUNDS - 1]);
    }
}
