//! The append-only file: one io_uring, one linked write + fsync per record.
use io_uring::{opcode, squeue::Flags, types, IoUring};
use std::fs::{File, OpenOptions};
use std::io::{Error, Read, Result};
use std::os::fd::AsRawFd;

const WRITE: u64 = 1;
const SYNC: u64 = 2;

pub struct Aof {
    ring: IoUring,
    file: File,
    end: u64, // where the next record goes
    pub syncs: u64,
}

impl Aof {
    /// Open (or create) the log and return it with what it holds already.
    pub fn open(path: &str) -> Result<(Aof, Vec<u8>)> {
        let mut file = OpenOptions::new()
            .read(true).write(true).create(true).open(path)?;
        let mut old = Vec::new();
        file.read_to_end(&mut old)?;
        let end = old.len() as u64;
        let ring = IoUring::new(4)?;
        Ok((Aof { ring, file, end, syncs: 0 }, old))
    }

    /// Cut off a torn record at the end, left by a crash mid-write.
    pub fn truncate(&mut self, len: u64) -> Result<()> {
        self.file.set_len(len)?;
        self.end = len;
        Ok(())
    }

    /// Append one record and return when it is on disk.
    pub fn append(&mut self, rec: &[u8]) -> Result<()> {
        let fd = types::Fd(self.file.as_raw_fd());
        let mut done = 0;
        while done < rec.len() {
            let rest = &rec[done..];
            let write = opcode::Write::new(fd, rest.as_ptr(), rest.len() as _)
                .offset(self.end)
                .build()
                .flags(Flags::IO_LINK)
                .user_data(WRITE);
            let sync = opcode::Fsync::new(fd).build().user_data(SYNC);
            // Safety: `rest` borrows the caller's record, which outlives
            // this call, and we wait below for both completions.
            unsafe { self.ring.submission().push_multiple(&[write, sync]) }
                .expect("SQ has room for 2");
            self.ring.submit_and_wait(2)?;
            let (mut wrote, mut synced) = (0, 0);
            for cqe in self.ring.completion() {
                match cqe.user_data() {
                    WRITE => wrote = cqe.result(),
                    _ => synced = cqe.result(),
                }
            }
            if wrote < 0 {
                return Err(Error::from_raw_os_error(-wrote));
            }
            self.end += wrote as u64;
            done += wrote as usize;
            self.syncs += 1;
            // A short write breaks the link and the fsync is cancelled:
            // go round again, write the rest and sync it.
            if synced == -libc::ECANCELED {
                continue;
            }
            if synced < 0 {
                return Err(Error::from_raw_os_error(-synced));
            }
        }
        Ok(())
    }
}
