//! The baseline: copy SRC to DST one block at a time with pread and pwrite.
//! Usage: qcp-sync SRC DST [BLOCK_KIB]
use std::fs::{File, OpenOptions};
use std::os::unix::fs::FileExt;
use std::{env, io};

fn main() -> io::Result<()> {
    let a: Vec<String> = env::args().collect();
    let bs = a.get(3).map_or(128, |s| s.parse().unwrap()) * 1024;
    let src = File::open(&a[1])?;
    let dst = OpenOptions::new().write(true).create(true).truncate(true)
        .open(&a[2])?;
    let size = src.metadata()?.len();
    let mut buf = vec![0u8; bs];
    let mut off = 0u64;
    while off < size {
        let len = bs.min((size - off) as usize);
        src.read_exact_at(&mut buf[..len], off)?;
        dst.write_all_at(&buf[..len], off)?;
        off += len as u64;
    }
    Ok(())
}
