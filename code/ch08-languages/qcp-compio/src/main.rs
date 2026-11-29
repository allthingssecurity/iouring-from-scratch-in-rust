//! Copy SRC to DST with QD tasks, each copying one block at a time.
//! compio: owned buffers again; the result comes back as a BufResult.
//! Usage: qcp-compio SRC DST [BLOCK_KIB] [QD]
use compio::buf::{IntoInner, IoBuf};
use compio::fs::{File, OpenOptions};
use compio::io::{AsyncReadAtExt, AsyncWriteAtExt};
use compio::BufResult;
use std::{cell::Cell, env, io, rc::Rc};

async fn worker(src: Rc<File>, dst: Rc<File>, next: Rc<Cell<u64>>,
                size: u64, bs: usize) -> io::Result<()> {
    let mut buf = vec![0u8; bs];
    while next.get() < size {
        let off = next.get();
        let len = bs.min((size - off) as usize);
        next.set(off + len as u64);
        let BufResult(res, slice) = src.read_exact_at(buf.slice(..len), off)
            .await;
        res?;
        let BufResult(res, slice) = (&*dst).write_all_at(slice, off).await;
        res?;
        buf = slice.into_inner();
    }
    Ok(())
}

#[compio::main]
async fn main() -> io::Result<()> {
    let a: Vec<String> = env::args().collect();
    let bs = a.get(3).map_or(128, |s| s.parse().unwrap()) * 1024;
    let qd: usize = a.get(4).map_or(8, |s| s.parse().unwrap());
    let src = Rc::new(File::open(&a[1]).await?);
    let size = src.metadata().await?.len();
    let dst = OpenOptions::new().write(true).create(true).truncate(true)
        .open(&a[2]).await?;
    let (dst, next) = (Rc::new(dst), Rc::new(Cell::new(0)));
    let tasks: Vec<_> = (0..qd)
        .map(|_| compio::runtime::spawn(worker(src.clone(), dst.clone(),
                                               next.clone(), size, bs)))
        .collect();
    for t in tasks {
        t.await.expect("worker panicked")?;
    }
    Ok(())
}
