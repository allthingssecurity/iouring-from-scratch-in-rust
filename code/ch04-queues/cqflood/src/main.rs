//! Overflow the CQ on purpose: submit more NOPs than the CQ holds and
//! never reap. `cqflood` shows the flags and counters step by step;
//! `cqflood mass N` leaves N CQEs unreaped and measures kernel memory.
use rawring::*;
use std::time::Instant;
use std::{env, fs, io};

fn nops(ring: &mut Ring, n: u32, first: u64) -> io::Result<u32> {
    for i in 0..n {
        let sqe = ring.next_sqe().expect("SQ full");
        sqe.opcode = IORING_OP_NOP;
        sqe.user_data = first + i as u64;
    }
    // Safety: NOPs point at no memory.
    let to_submit = unsafe { ring.flush() };
    ring.enter(to_submit, 0, 0)
}

fn state(ring: &Ring) -> String {
    let flag = ring.sq_flags() & IORING_SQ_CQ_OVERFLOW != 0;
    format!("CQEs in ring {:>2}, sq_flags CQ_OVERFLOW {}, overflow \
        counter {}", ring.cq_ready(), flag as u8, ring.cq_overflow())
}

fn reap_all(ring: &mut Ring) -> Vec<u64> {
    std::iter::from_fn(|| ring.reap()).map(|c| c.user_data).collect()
}

fn steps() -> io::Result<()> {
    let mut ring = Ring::new(4)?;
    let p = ring.params;
    let nodrop = p.features & IORING_FEAT_NODROP != 0;
    println!("sq_entries {} cq_entries {} NODROP {}", p.sq_entries,
        p.cq_entries, nodrop);
    for round in 0..4 {
        let n = nops(&mut ring, 4, round * 4 + 1)?;
        println!("enter #{}: submitted {n}; {}", round + 1, state(&ring));
    }
    let n = ring.enter(0, 0, IORING_ENTER_GETEVENTS);
    println!("enter(0, 0, GETEVENTS) = {n:?}; {}", state(&ring));
    let n = nops(&mut ring, 4, 17);
    println!("enter #5 with a full CQ: {n:?}; {}", state(&ring));
    loop {
        let got = reap_all(&mut ring);
        println!("reaped {:?}; {}", got, state(&ring));
        if ring.sq_flags() & IORING_SQ_CQ_OVERFLOW == 0 && got.is_empty() {
            return Ok(());
        }
        let n = ring.enter(0, 0, IORING_ENTER_GETEVENTS)?;
        println!("enter(0, 0, GETEVENTS) = {n}; {}", state(&ring));
    }
}

/// Kernel slab memory charged to our cgroup, and the system's, in KiB.
fn slab_kib() -> (u64, u64) {
    let cg = fs::read_to_string("/proc/self/cgroup").unwrap_or_default();
    let path = cg.trim().trim_start_matches("0::");
    let stat = fs::read_to_string(format!("/sys/fs/cgroup{path}/memory.stat"))
        .unwrap_or_default();
    let ours = stat.lines()
        .find_map(|l| l.strip_prefix("slab_unreclaimable "))
        .and_then(|v| v.parse::<u64>().ok()).unwrap_or(0) / 1024;
    let mi = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let sys = mi.lines().find_map(|l| l.strip_prefix("SUnreclaim:"))
        .and_then(|v| v.trim().trim_end_matches(" kB").parse().ok())
        .unwrap_or(0);
    (ours, sys)
}

fn mass(total: u64) -> io::Result<()> {
    let mut ring = Ring::new(256)?;
    let (cg0, sys0) = slab_kib();
    let start = Instant::now();
    let mut sent = 0;
    while sent < total {
        sent += nops(&mut ring, 256, sent + 1)? as u64;
    }
    let t = start.elapsed();
    let (cg1, sys1) = slab_kib();
    println!("{sent} NOPs submitted in {t:.2?}, none reaped; {}",
        state(&ring));
    println!("unreclaimable slab: our cgroup {} -> {} KiB (+{}), \
        system {} -> {} KiB (+{})", cg0, cg1, cg1 - cg0, sys0, sys1,
        sys1 - sys0);
    let extra = (cg1 - cg0) * 1024 / (total - ring.cq_ready() as u64);
    println!("about {extra} bytes of kernel memory per overflowed CQE");
    let start = Instant::now();
    let (mut n, mut in_order, mut last) = (0u64, true, 0u64);
    loop {
        while let Some(c) = ring.reap() {
            in_order &= c.user_data == last + 1;
            last = c.user_data;
            n += 1;
        }
        if ring.sq_flags() & IORING_SQ_CQ_OVERFLOW == 0 {
            break;
        }
        ring.enter(0, 0, IORING_ENTER_GETEVENTS)?;
    }
    let (cg2, _) = slab_kib();
    println!("reaped {n} in {:.2?}, in submission order: {in_order}; \
        cgroup slab now {cg2} KiB", start.elapsed());
    Ok(())
}

fn main() -> io::Result<()> {
    let args: Vec<String> = env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("mass") => mass(args[2].parse().expect("N")),
        _ => steps(),
    }
}
