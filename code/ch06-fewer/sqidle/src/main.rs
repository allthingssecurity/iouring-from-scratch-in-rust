//! Watch a SQPOLL thread go from busy to idle-spinning to asleep.
//! Usage: sqidle IDLE_MS     (SQCPU=n pins the thread, default CPU 0)
//! For 1 s we keep it fed with NOPs, then submit nothing for IDLE_MS +
//! 1.5 s, printing its CPU use every 250 ms and whether it asked for a
//! wakeup (IORING_SQ_NEED_WAKEUP). Then one NOP shows the wakeup cost.
use io_uring::{opcode, IoUring};
use std::time::{Duration, Instant};

/// utime + stime of the SQPOLL thread, in clock ticks (1/100 s).
fn sqp_ticks() -> u64 {
    for t in std::fs::read_dir("/proc/self/task").unwrap().flatten() {
        let comm = std::fs::read_to_string(t.path().join("comm")).unwrap();
        if comm.starts_with("iou-sqp") {
            let st = std::fs::read_to_string(t.path().join("stat")).unwrap();
            let f: Vec<&str> = st.rsplit(") ").next().unwrap().split(' ')
                .collect();
            let n = |i: usize| f[i].parse::<u64>().unwrap();
            return n(11) + n(12);
        }
    }
    0
}

/// One NOP through the SQPOLL ring; returns (latency, needed an enter).
fn one_nop(ring: &mut IoUring) -> (Duration, bool) {
    let t = Instant::now();
    let nop = opcode::Nop::new().build();
    let mut sq = ring.submission();
    // Safety: a NOP references no memory.
    unsafe { sq.push(&nop).unwrap() };
    sq.sync();
    let wake = sq.need_wakeup();
    drop(sq);
    if wake {
        ring.submit().unwrap(); // io_uring_enter with SQ_WAKEUP
    }
    while ring.completion().next().is_none() {
        std::hint::spin_loop();
    }
    (t.elapsed(), wake)
}

fn main() -> std::io::Result<()> {
    let arg = std::env::args().nth(1);
    let idle: u32 = arg.map_or(1000, |v| v.parse().unwrap());
    let cpu = std::env::var("SQCPU").map_or(0, |v| v.parse().unwrap());
    let mut ring = IoUring::builder()
        .setup_sqpoll(idle)
        .setup_sqpoll_cpu(cpu)
        .build(64)?;
    let t0 = Instant::now();
    let (mut last_t, mut last_k) = (t0, sqp_ticks());
    let (mut nops, mut enters) = (0, 0);
    let end = Duration::from_millis(1000 + idle as u64 + 1500);
    while t0.elapsed() < end {
        if t0.elapsed() < Duration::from_millis(1000) {
            enters += one_nop(&mut ring).1 as u64;
            nops += 1;
        } else {
            std::thread::sleep(Duration::from_millis(10));
        }
        if last_t.elapsed() >= Duration::from_millis(250) {
            let k = sqp_ticks();
            let ms = last_t.elapsed().as_millis() as f64;
            let pct = (k - last_k) as f64 * 10.0 / ms * 100.0;
            let wake = ring.submission().need_wakeup();
            println!(
                "t={:5} ms  SQPOLL thread CPU {:3.0}%  need_wakeup={}",
                t0.elapsed().as_millis(), pct, wake as u8
            );
            (last_t, last_k) = (Instant::now(), k);
        }
    }
    println!("busy second: {nops} NOPs, {enters} io_uring_enter calls");
    let (lat, wake) = one_nop(&mut ring);
    println!("NOP after the idle period: {lat:?} (needed an enter: {wake})");
    let (lat, wake) = one_nop(&mut ring);
    println!("next NOP, thread awake:    {lat:?} (needed an enter: {wake})");
    Ok(())
}
