//! uringtl: turn uringtl.bt's event lines into a per-request timeline and
//! a summary of where requests waited and for how long.
//! Usage: uringtl [--timeline N] [--from MS] FILE   ("-" reads stdin)
use std::collections::{BTreeMap, HashMap};
use std::io::{self, BufRead, BufReader};

struct Ev {
    t0: u64,  // submit time, ns since tracing began
    lat: u64, // submit to CQE, ns
    tid: u32,
    cpu0: u32,
    cpu1: u32,
    op: u8,
    user_data: String,
    res: i32,
    cflags: u32,
    path: u32,
    comm: String,
}

/// The way a request went through the kernel, from the tracepoints seen.
fn path_name(p: u32) -> String {
    let base = if p & 1 != 0 {
        "io-wq" // handed to a kernel worker thread
    } else if p & 2 != 0 {
        "poll" // not ready: a poll handler waits, then task work retries
    } else if p & 8 != 0 {
        "inline" // done before the submitting syscall returned
    } else {
        "async" // issued; a completion callback (disk, page cache) ends it
    };
    if p & 16 != 0 { format!("{base}+link") } else { base.to_string() }
}

fn parse(line: &str) -> Option<Ev> {
    let f: Vec<&str> = line.split_whitespace().collect();
    if f.len() < 12 || f[0] != "E" {
        return None;
    }
    Some(Ev {
        t0: f[1].parse().ok()?,
        lat: f[2].parse().ok()?,
        tid: f[3].parse().ok()?,
        cpu0: f[4].parse().ok()?,
        cpu1: f[5].parse().ok()?,
        op: f[6].parse().ok()?,
        user_data: f[7].to_string(),
        res: f[8].parse().ok()?,
        cflags: f[9].parse().ok()?,
        path: f[10].parse().ok()?,
        comm: f[11..].join(" "),
    })
}

fn pct(sorted: &[u64], p: f64) -> f64 {
    let i = ((sorted.len() as f64 * p).ceil() as usize).saturating_sub(1);
    sorted[i.min(sorted.len() - 1)] as f64 / 1000.0
}

fn main() -> io::Result<()> {
    let mut timeline = 20usize;
    let mut from_ms = 0.0f64;
    let mut file = "-".to_string();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--timeline" => timeline = args.next().unwrap().parse().unwrap(),
            "--from" => from_ms = args.next().unwrap().parse().unwrap(),
            _ => file = a,
        }
    }
    let input: Box<dyn BufRead> = if file == "-" {
        Box::new(BufReader::new(io::stdin()))
    } else {
        Box::new(BufReader::new(std::fs::File::open(&file)?))
    };
    let (mut evs, mut names) = (Vec::new(), HashMap::new());
    for line in input.lines() {
        let line = line?;
        if let Some(e) = parse(&line) {
            evs.push(e);
        } else if let Some(rest) = line.strip_prefix("@names[") {
            // bpftrace prints the opcode names it saw: "@names[22]: READ"
            if let Some((n, name)) = rest.split_once("]: ") {
                names.insert(n.parse::<u8>().unwrap_or(0), name.to_string());
            }
        } else if line.contains("Lost") {
            println!("bpftrace: {line}");
        }
    }
    evs.sort_by_key(|e| e.t0);
    let name = |op: u8| names.get(&op).cloned().unwrap_or(op.to_string());
    print_timeline(&evs, &name, timeline, from_ms);
    print_summary(&evs, &name);
    Ok(())
}

fn print_timeline(evs: &[Ev], name: &dyn Fn(u8) -> String, n: usize,
                  from_ms: f64) {
    if n == 0 {
        return;
    }
    let from = (from_ms * 1e6) as u64;
    let first: Vec<&Ev> = evs.iter().filter(|e| e.t0 >= from).take(n)
        .collect();
    let Some(base) = first.first().map(|e| e.t0) else { return };
    println!("{:>8} {:>8} {:<11} {:>10} {:>6} {:<11} {:>6} cpu posted by",
             "sub ms", "took us", "opcode", "user_data", "result", "path",
             "tid");
    for e in first {
        let more = if e.cflags & 2 != 0 { " (more)" } else { "" };
        println!("{:>8.3} {:>8.1} {:<11} {:>10} {:>6} {:<11} {:>6} {}>{} {}{}",
                 (e.t0 - base) as f64 / 1e6, e.lat as f64 / 1e3, name(e.op),
                 short(&e.user_data), e.res, path_name(e.path), e.tid,
                 e.cpu0, e.cpu1, e.comm, more);
    }
    println!();
}

fn short(ud: &str) -> String {
    // PostgreSQL and Dragonfly put pointers in user_data; keep the end.
    if ud.len() > 10 { format!("..{}", &ud[ud.len() - 8..]) }
    else { ud.to_string() }
}

fn print_summary(evs: &[Ev], name: &dyn Fn(u8) -> String) {
    let mut groups: BTreeMap<(String, String), Vec<u64>> = BTreeMap::new();
    let mut cpu = [[0u64; 2]; 2]; // [submitted on, completed on][cpu]
    for e in evs {
        groups.entry((name(e.op), path_name(e.path))).or_default()
            .push(e.lat);
        if e.cpu0 < 2 { cpu[0][e.cpu0 as usize] += 1 }
        if e.cpu1 < 2 { cpu[1][e.cpu1 as usize] += 1 }
    }
    println!("{:<12} {:<11} {:>7} {:>9} {:>9} {:>10}",
             "opcode", "path", "CQEs", "p50 us", "p99 us", "max us");
    for ((op, path), mut lat) in groups {
        lat.sort_unstable();
        println!("{:<12} {:<11} {:>7} {:>9.1} {:>9.1} {:>10.1}", op, path,
                 lat.len(), pct(&lat, 0.5), pct(&lat, 0.99),
                 *lat.last().unwrap() as f64 / 1e3);
    }
    println!("CQEs {}; by CPU 0/1: submitted {}/{}, completed {}/{}",
             evs.len(), cpu[0][0], cpu[0][1], cpu[1][0], cpu[1][1]);
}
