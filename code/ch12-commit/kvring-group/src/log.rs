//! A log with group commit. Threads append records to a shared buffer; the
//! first one that needs its record on disk becomes the leader and writes
//! everything appended so far with one linked write + sync, while the
//! others wait. When it is done, one of the threads that arrived during
//! that sync leads the next commit, taking all of them with it.
use io_uring::{opcode, squeue::Flags, types, IoUring};
use std::fs::{File, OpenOptions};
use std::io::{Error, Read, Result, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::sync::{Condvar, Mutex, MutexGuard};

#[derive(Clone, Copy, PartialEq)]
pub enum Sync {
    Fsync,     // write, linked to IORING_OP_FSYNC
    Fdatasync, // the same with IORING_FSYNC_DATASYNC
    ODsync,    // file opened with O_DSYNC: every write waits for the disk
    RwfDsync,  // RWF_DSYNC on each write: the same, per request
    Never,     // no sync at all: what the disk is costing us
    Syscalls,  // no io_uring: pwrite() then fdatasync(), two system calls
}

pub struct State {
    pending: Vec<u8>, // records nobody has started writing yet
    pub appended: u64, // records appended so far
    durable: u64,      // records known to be on disk
    leading: bool,     // a leader is writing a batch right now
    end: u64,          // file offset of the next batch
    pub commits: u64,
}

pub struct Log {
    pub state: Mutex<State>,
    done: Condvar,
    ring: Mutex<IoUring>, // only the leader takes it, so it never waits
    file: File,
    sync: Sync,
}

const WRITE: u64 = 1;
const SYNC: u64 = 2;

impl Log {
    /// Open (or create) the log; return it with the bytes it holds. With
    /// `prealloc_mb`, a new log is first filled with zeros and synced, so
    /// later writes never grow the file (PostgreSQL does this to WAL).
    pub fn open(path: &str, sync: Sync, prealloc_mb: usize)
        -> Result<(Log, Vec<u8>)> {
        let mut opts = OpenOptions::new();
        opts.read(true).write(true).create(true);
        if sync == Sync::ODsync {
            opts.custom_flags(libc::O_DSYNC);
        }
        let mut file = opts.open(path)?;
        let mut old = Vec::new();
        file.read_to_end(&mut old)?;
        if old.is_empty() && prealloc_mb > 0 {
            let mb = vec![0u8; 1 << 20];
            for _ in 0..prealloc_mb {
                file.write_all(&mb)?;
            }
            file.sync_all()?;
        }
        let state = State {
            pending: Vec::new(), appended: 0, durable: 0,
            leading: false, end: 0, commits: 0,
        };
        let ring = Mutex::new(IoUring::new(4)?);
        let log = Log { state: Mutex::new(state), done: Condvar::new(),
                        ring, file, sync };
        Ok((log, old))
    }

    /// After replay: the next record goes at `end`. A torn record (or
    /// the zeros of a preallocated log) after it gets overwritten.
    pub fn set_end(&self, end: u64) {
        self.state.lock().unwrap().end = end;
    }

    pub fn append(&self, st: &mut State, rec: &[u8]) {
        st.pending.extend_from_slice(rec);
        st.appended += 1;
    }

    /// Return once the first `need` records are on disk, leading a
    /// commit ourselves if nobody else is.
    pub fn wait_durable<'a>(&'a self, mut st: MutexGuard<'a, State>,
        need: u64) -> MutexGuard<'a, State> {
        while st.durable < need {
            if st.leading {
                st = self.done.wait(st).unwrap();
                continue;
            }
            st.leading = true;
            let mut batch = std::mem::take(&mut st.pending);
            let (upto, off) = (st.appended, st.end);
            st.end += batch.len() as u64;
            drop(st); // others may append while we write
            if let Err(e) = self.commit(&batch, off) {
                // A failed sync leaves the file in an unknown state:
                // like Redis and PostgreSQL, stop rather than guess.
                eprintln!("log write failed: {e}; exiting");
                std::process::exit(1);
            }
            st = self.state.lock().unwrap();
            st.leading = false;
            st.durable = upto;
            st.commits += 1;
            if st.pending.is_empty() {
                batch.clear();
                st.pending = batch; // keep the allocation
            }
            self.done.notify_all();
        }
        st
    }

    /// Write one batch at `off` and make it durable: one enter, or two
    /// system calls without io_uring.
    fn commit(&self, batch: &[u8], mut off: u64) -> Result<()> {
        if self.sync == Sync::Syscalls {
            use std::os::unix::fs::FileExt;
            self.file.write_all_at(batch, off)?;
            return self.file.sync_data();
        }
        let fd = types::Fd(self.file.as_raw_fd());
        let mut ring = self.ring.lock().unwrap();
        let mut done = 0;
        while done < batch.len() {
            let rest = &batch[done..];
            let mut w = opcode::Write::new(fd, rest.as_ptr(), rest.len() as _)
                .offset(off);
            if self.sync == Sync::RwfDsync {
                w = w.rw_flags(libc::RWF_DSYNC);
            }
            let w = w.build().user_data(WRITE);
            let flags = match self.sync {
                Sync::Fsync => Some(types::FsyncFlags::empty()),
                Sync::Fdatasync => Some(types::FsyncFlags::DATASYNC),
                _ => None,
            };
            // Safety: `batch` outlives this function and we wait for
            // every completion before returning or going round again.
            let n = unsafe {
                let mut sq = ring.submission();
                match flags {
                    Some(f) => {
                        let s = opcode::Fsync::new(fd).flags(f).build();
                        sq.push_multiple(&[w.flags(Flags::IO_LINK),
                                           s.user_data(SYNC)])
                            .expect("room for 2");
                        2
                    }
                    None => {
                        sq.push(&w).expect("room for 1");
                        1
                    }
                }
            };
            ring.submit_and_wait(n)?;
            let (mut wrote, mut synced) = (0, 0);
            for cqe in ring.completion() {
                match cqe.user_data() {
                    WRITE => wrote = cqe.result(),
                    _ => synced = cqe.result(),
                }
            }
            if wrote < 0 {
                return Err(Error::from_raw_os_error(-wrote));
            }
            off += wrote as u64;
            done += wrote as usize;
            // -ECANCELED: a short write broke the link. Write the rest.
            if synced < 0 && synced != -libc::ECANCELED {
                return Err(Error::from_raw_os_error(-synced));
            }
        }
        Ok(())
    }
}
