//! Chapter 12's group commit, moved onto the thread's own ring. A client
//! that needs its records on disk and finds no commit running becomes the
//! leader: it submits one linked write + fdatasync and awaits it, and the
//! thread goes on serving other clients until the CQEs arrive. Clients
//! that arrive meanwhile wait on the log, not on the disk.
use io_uring::{opcode, squeue::Flags, types};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Result, Write};
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::task::{Poll, Waker};
use uringrt::Op;

/// Commits and records of every thread's log, for AOFSTATS.
pub static COMMITS: AtomicU64 = AtomicU64::new(0);
pub static RECORDS: AtomicU64 = AtomicU64::new(0);

#[derive(Default)]
struct State {
    pending: Vec<u8>, // records nobody has started writing yet
    appended: u64,    // records appended so far
    durable: u64,     // records known to be on disk
    end: u64,         // file offset of the next batch
    leading: bool,    // a commit is in flight
    commits: u64,
}

pub struct Log {
    file: File,
    sync: bool, // false: write only, for reference (--sync none)
    st: RefCell<State>,
    waiters: RefCell<Vec<Waker>>,
    // Keys written since the last commit, with their record number: a GET
    // waits only if the value it read is not on disk yet.
    dirty: RefCell<HashMap<Vec<u8>, u64>>,
    barrier: Cell<u64>, // last write with no key (FLUSHALL)
}

impl Log {
    /// Open (or create) the log; return it with the bytes it holds. A new
    /// log is preallocated with zeros, as chapter 12 found pays.
    pub fn open(path: &str, sync: bool, prealloc_mb: usize)
        -> Result<(Log, Vec<u8>)> {
        let mut file = OpenOptions::new().read(true).write(true)
            .create(true).truncate(false).open(path)?;
        let mut old = Vec::new();
        file.read_to_end(&mut old)?;
        if old.is_empty() && prealloc_mb > 0 {
            let mb = vec![0u8; 1 << 20];
            for _ in 0..prealloc_mb {
                file.write_all(&mb)?;
            }
            file.sync_all()?;
        }
        let log = Log { file, sync, st: Default::default(),
            waiters: Default::default(), dirty: Default::default(),
            barrier: Cell::new(0) };
        Ok((log, old))
    }

    pub fn set_end(&self, end: u64) {
        self.st.borrow_mut().end = end;
    }

    /// Record a write command that has just run; returns its number.
    pub fn append(&self, rec: &[u8], keys: &[Vec<u8>]) -> u64 {
        let mut st = self.st.borrow_mut();
        st.pending.extend_from_slice(rec);
        st.appended += 1;
        RECORDS.fetch_add(1, Relaxed);
        let mut dirty = self.dirty.borrow_mut();
        for k in keys {
            dirty.insert(k.clone(), st.appended);
        }
        if keys.is_empty() {
            self.barrier.set(st.appended);
        }
        st.appended
    }

    /// The record a read of `keys` must wait for (0: nothing to wait for).
    pub fn need_for(&self, keys: &[Vec<u8>]) -> u64 {
        let dirty = self.dirty.borrow();
        keys.iter().filter_map(|k| dirty.get(k).copied())
            .fold(self.barrier.get(), u64::max)
    }

    pub fn appended(&self) -> u64 {
        self.st.borrow().appended
    }

    /// Return once the first `need` records are on disk.
    pub async fn durable(&self, need: u64) {
        loop {
            let (batch, upto, off) = {
                let mut st = self.st.borrow_mut();
                if st.durable >= need {
                    return;
                }
                if st.leading {
                    drop(st);
                    self.wait().await; // the leader wakes us when done
                    continue;
                }
                st.leading = true;
                let batch = std::mem::take(&mut st.pending);
                let off = st.end;
                st.end += batch.len() as u64;
                (batch, st.appended, off)
            };
            let mut batch = self.commit(batch, off).await;
            let mut st = self.st.borrow_mut();
            st.leading = false;
            st.durable = upto;
            st.commits += 1;
            COMMITS.fetch_add(1, Relaxed);
            if st.pending.is_empty() {
                batch.clear();
                st.pending = batch; // keep the allocation
            }
            self.dirty.borrow_mut().retain(|_, n| *n > upto);
            for w in self.waiters.borrow_mut().drain(..) {
                w.wake();
            }
        }
    }

    /// Park until the leader's commit completes.
    async fn wait(&self) {
        let mut parked = false;
        std::future::poll_fn(|cx| {
            if parked {
                return Poll::Ready(());
            }
            parked = true;
            self.waiters.borrow_mut().push(cx.waker().clone());
            Poll::Pending
        })
        .await
    }

    /// Write `batch` at `off` and make it durable: a WRITE linked to an
    /// FSYNC(DATASYNC), two SQEs that go in with the next enter.
    async fn commit(&self, mut batch: Vec<u8>, mut off: u64) -> Vec<u8> {
        let fd = types::Fd(self.file.as_raw_fd());
        let mut done = 0;
        while done < batch.len() {
            let rest = &batch[done..];
            let w = opcode::Write::new(fd, rest.as_ptr(), rest.len() as _)
                .offset(off).build();
            // Safety: the write points into `batch`, which its Op owns
            // until the CQE; the fsync points at no memory of ours. The
            // two Ops are pushed back to back, so the link holds.
            let (wrote, synced) = unsafe {
                if self.sync {
                    let s = opcode::Fsync::new(fd)
                        .flags(types::FsyncFlags::DATASYNC).build();
                    let wop = Op::new(w.flags(Flags::IO_LINK), batch);
                    let sop = Op::new(s, ());
                    let (wd, sd) = (wop.await, sop.await);
                    batch = wd.data;
                    (wd.res, sd.res)
                } else {
                    let wd = Op::new(w, batch).await;
                    batch = wd.data;
                    (wd.res, 0)
                }
            };
            // A failed write or sync leaves the file in an unknown state:
            // like Redis and PostgreSQL, stop rather than guess.
            if wrote < 0 || (synced < 0 && synced != -libc::ECANCELED) {
                eprintln!("log write failed: {wrote} {synced}; exiting");
                std::process::exit(1);
            }
            // -ECANCELED: a short write broke the link. Write the rest.
            off += wrote as u64;
            done += wrote as usize;
        }
        batch
    }
}
