//! ucp: copy a file or a directory tree with many reads and writes in
//! flight on one io_uring. Each chunk is a read linked to a write of the
//! same buffer, so the kernel starts the write without asking us.
use io_uring::{opcode, squeue::Flags, types, IoUring};
use std::alloc::{alloc_zeroed, Layout};
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::{symlink, OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::time::{Duration, Instant};

const USAGE: &str = "usage: ucp [-q DEPTH] [-b KiB] [--direct] [--fixed] \
[--nolink] [--splice] [--noalloc] [--rate MB/s] SRC DST";
const ALIGN: usize = 4096; // the logical block size O_DIRECT needs

#[derive(Clone, Copy, PartialEq)]
enum Mode { Linked, Unlinked, Splice }

struct Opts {
    qd: usize,
    bs: usize,
    direct: bool,
    fixed: bool,
    mode: Mode,
    prealloc: bool,
    rate: f64, // bytes per second, 0 for no limit
}

struct Slot {
    buf: *mut u8,
    pipe: [RawFd; 2],
    off: u64,
    len: u32,
    got: i32, // result of the first half of the pair
}

struct Copier {
    ring: IoUring,
    slots: Vec<Slot>,
    o: Opts,
    start: Instant,
    submitted: u64, // bytes handed to the kernel so far
    enters: u64,
    fallbacks: u64,
    files: u64,
    vanished: u64,
    cq: Vec<(u64, i32)>, // CQEs reaped in one go, reused
}

fn main() {
    let (o, src, dst) = parse_args().unwrap_or_else(|e| {
        eprintln!("ucp: {e}\n{USAGE}");
        std::process::exit(2)
    });
    let mut c = Copier::new(o).expect("ring setup");
    if let Err(e) = c.copy_tree(Path::new(&src), Path::new(&dst)) {
        eprintln!("ucp: {e}");
        std::process::exit(1);
    }
    let secs = c.start.elapsed().as_secs_f64();
    println!(
        "ucp: {} files ({} vanished), {:.1} MB in {:.2} s = {:.1} MB/s, \
         {} enters, {} fallback chunks",
        c.files,
        c.vanished,
        c.submitted as f64 / 1e6,
        secs,
        c.submitted as f64 / 1e6 / secs,
        c.enters,
        c.fallbacks
    );
}

fn parse_args() -> Result<(Opts, String, String), String> {
    let mut o = Opts {
        qd: 8,
        bs: 1024 * 1024,
        direct: false,
        fixed: false,
        mode: Mode::Linked,
        prealloc: true,
        rate: 0.0,
    };
    let mut pos = Vec::new();
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        let mut num = |what: &str| -> Result<f64, String> {
            it.next()
                .and_then(|v| v.parse().ok())
                .ok_or(format!("{what} needs a number"))
        };
        match a.as_str() {
            "-q" => o.qd = num("-q")? as usize,
            "-b" => o.bs = num("-b")? as usize * 1024,
            "--rate" => o.rate = num("--rate")? * 1e6,
            "--direct" => o.direct = true,
            "--fixed" => o.fixed = true,
            "--nolink" => o.mode = Mode::Unlinked,
            "--splice" => o.mode = Mode::Splice,
            "--noalloc" => o.prealloc = false,
            _ if a.starts_with('-') => return Err(format!("unknown {a}")),
            _ => pos.push(a),
        }
    }
    if pos.len() != 2 || o.qd == 0 || o.bs % ALIGN != 0 {
        return Err("need SRC DST, -q > 0, -b a multiple of 4".into());
    }
    if o.mode == Mode::Splice && (o.direct || o.fixed) {
        return Err("--splice uses no buffers of ours".into());
    }
    let dst = pos.pop().unwrap();
    Ok((o, pos.pop().unwrap(), dst))
}

impl Copier {
    fn new(o: Opts) -> io::Result<Copier> {
        // Two SQEs per chunk in flight, so the SQ never fills up.
        let ring = IoUring::new((2 * o.qd) as u32)?;
        let layout = Layout::from_size_align(o.bs, ALIGN).unwrap();
        let mut slots = Vec::new();
        for _ in 0..o.qd {
            // Safety: layout has a non-zero size; the buffers are never
            // freed, so they outlive every operation that uses them.
            let buf = unsafe { alloc_zeroed(layout) };
            let mut pipe = [-1; 2];
            if o.mode == Mode::Splice {
                pipe = make_pipe(o.bs)?;
            }
            slots.push(Slot { buf, pipe, off: 0, len: 0, got: 0 });
        }
        if o.fixed {
            let iov: Vec<libc::iovec> = slots
                .iter()
                .map(|s| libc::iovec { iov_base: s.buf.cast(), iov_len: o.bs })
                .collect();
            // Safety: the buffers live as long as the ring (see above).
            unsafe { ring.submitter().register_buffers(&iov)? };
        }
        Ok(Copier {
            ring,
            slots,
            o,
            start: Instant::now(),
            submitted: 0,
            enters: 0,
            fallbacks: 0,
            files: 0,
            vanished: 0,
            cq: Vec::new(),
        })
    }

    fn copy_tree(&mut self, src: &Path, dst: &Path) -> io::Result<()> {
        // A live database deletes files while we copy (old WAL segments):
        // count them and go on, as a backup tool must.
        let meta = match fs::symlink_metadata(src) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                self.vanished += 1;
                return Ok(());
            }
            m => m?,
        };
        let ft = meta.file_type();
        if ft.is_dir() {
            fs::create_dir_all(dst)?;
            fs::set_permissions(dst, meta.permissions())?;
            let mut names = Vec::new();
            for e in fs::read_dir(src)? {
                names.push(e?.file_name());
            }
            names.sort();
            for n in names {
                self.copy_tree(&src.join(&n), &dst.join(&n))?;
            }
        } else if ft.is_symlink() {
            let _ = fs::remove_file(dst);
            symlink(fs::read_link(src)?, dst)?;
        } else if ft.is_file() {
            let mode = meta.permissions().mode();
            match self.copy_file(src, dst, meta.len(), mode) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    self.vanished += 1
                }
                r => r?,
            }
        }
        Ok(())
    }

    fn copy_file(&mut self, src: &Path, dst: &Path, size: u64, mode: u32)
        -> io::Result<()> {
        let flags = if self.o.direct { libc::O_DIRECT } else { 0 };
        let s = OpenOptions::new().read(true).custom_flags(flags).open(src)?;
        let d = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(mode)
            .custom_flags(flags)
            .open(dst)?;
        if self.o.prealloc && size > 0 {
            // Writes into allocated space don't extend the file, so ext4
            // need not wait for each one to finish before the next.
            // Safety: plain syscall on an fd we own.
            unsafe { libc::fallocate(d.as_raw_fd(), 0, 0, size as i64) };
        }
        // O_DIRECT moves whole blocks only: the ring copies the aligned
        // body, and a tail shorter than a block goes through the cache.
        let body = if self.o.direct { size / ALIGN as u64 * ALIGN as u64 }
                   else { size };
        self.copy_range(&s, &d, body)?;
        if body < size {
            for f in [&s, &d] {
                // Safety: F_SETFL on an fd we own; clears O_DIRECT.
                unsafe { libc::fcntl(f.as_raw_fd(), libc::F_SETFL, 0) };
            }
            let n = (size - body) as usize;
            sync_copy(&s, &d, self.slots[0].buf, body, n)?;
            self.submitted += n as u64;
        }
        self.files += 1;
        Ok(())
    }

    /// The pipeline: keep up to qd chunks in flight until `len` is copied.
    fn copy_range(&mut self, s: &File, d: &File, len: u64) -> io::Result<()> {
        let (sfd, dfd) = (s.as_raw_fd(), d.as_raw_fd());
        let mut free: Vec<usize> = (0..self.o.qd).collect();
        let mut next = 0u64;
        while next < len || free.len() < self.o.qd {
            let mut deadline = None;
            while next < len && !free.is_empty() {
                let n = (len - next).min(self.o.bs as u64) as u32;
                if let Some(t) = self.not_before(n) {
                    deadline = Some(t); // over the rate: wait a little
                    break;
                }
                let i = free.pop().unwrap();
                self.push_chunk(i, sfd, dfd, next, n);
                next += n as u64;
                self.submitted += n as u64;
            }
            if free.len() == self.o.qd {
                if let Some(t) = deadline {
                    std::thread::sleep(t.saturating_duration_since(
                        Instant::now()));
                }
                continue;
            }
            self.enter(deadline)?;
            let mut cq = std::mem::take(&mut self.cq);
            let cqes = self.ring.completion();
            cq.extend(cqes.map(|e| (e.user_data(), e.result())));
            for &(ud, res) in &cq {
                let (i, second) = ((ud >> 1) as usize, ud & 1 == 1);
                if self.complete(i, second, res, s, d, dfd)? {
                    free.push(i);
                }
            }
            cq.clear();
            self.cq = cq;
        }
        Ok(())
    }

    /// If sending n more bytes now would break the rate limit, the
    /// time at which it won't.
    fn not_before(&self, n: u32) -> Option<Instant> {
        if self.o.rate == 0.0 {
            return None;
        }
        // One chunk of credit, so a slow start doesn't stall.
        let owed = (self.submitted + n as u64).saturating_sub(
            self.o.bs as u64);
        let t = self.start + Duration::from_secs_f64(owed as f64 / self.o.rate);
        (t > Instant::now()).then_some(t)
    }

    /// Submit what is queued and wait for one completion, or until
    /// the deadline when the rate limit is what holds us back.
    fn enter(&mut self, deadline: Option<Instant>) -> io::Result<()> {
        self.enters += 1;
        let Some(t) = deadline else {
            return self.ring.submit_and_wait(1).map(|_| ());
        };
        let left = t.saturating_duration_since(Instant::now());
        let ts = types::Timespec::new()
            .sec(left.as_secs())
            .nsec(left.subsec_nanos());
        let args = types::SubmitArgs::new().timespec(&ts);
        match self.ring.submitter().submit_with_args(1, &args) {
            Err(e) if e.raw_os_error() == Some(libc::ETIME) => Ok(()),
            r => r.map(|_| ()),
        }
    }

    fn push_chunk(&mut self, i: usize, sfd: RawFd, dfd: RawFd, off: u64,
                  len: u32) {
        let s = &mut self.slots[i];
        (s.off, s.len, s.got) = (off, len, 0);
        let (buf, pipe) = (s.buf, s.pipe);
        let (src, dst) = (types::Fd(sfd), types::Fd(dfd));
        let ud = (i as u64) << 1;
        let (first, second) = match self.o.mode {
            Mode::Splice => (
                opcode::Splice::new(src, off as i64, types::Fd(pipe[1]), -1,
                    len).build(),
                opcode::Splice::new(types::Fd(pipe[0]), -1, dst, off as i64,
                    len).build(),
            ),
            _ if self.o.fixed => (
                opcode::ReadFixed::new(src, buf, len, i as u16).offset(off)
                    .build(),
                opcode::WriteFixed::new(dst, buf, len, i as u16).offset(off)
                    .build(),
            ),
            _ => (
                opcode::Read::new(src, buf, len).offset(off).build(),
                opcode::Write::new(dst, buf, len).offset(off).build(),
            ),
        };
        let (first, second) = (first.user_data(ud), second.user_data(ud | 1));
        let mut sq = self.ring.submission();
        // Safety: the slot's buffer (or pipe) is not reused until the
        // chunk's last CQE has been reaped; the SQ has room for 2 x qd.
        unsafe {
            if self.o.mode == Mode::Unlinked {
                // complete() queues the write when the read is done
                sq.push(&first).expect("SQ full");
            } else {
                // The write starts when the read succeeds, and a read
                // that succeeds posts no CQE of its own.
                let f = Flags::IO_LINK | Flags::SKIP_SUCCESS;
                sq.push(&first.flags(f)).expect("SQ full");
                sq.push(&second).expect("SQ full");
            }
        }
    }

    /// Handle one CQE. Returns true when the chunk is done.
    fn complete(&mut self, i: usize, second: bool, res: i32, s: &File,
                d: &File, dfd: RawFd) -> io::Result<bool> {
        let (off, len) = (self.slots[i].off, self.slots[i].len);
        if !second {
            self.slots[i].got = res;
            if self.o.mode == Mode::Unlinked && res == len as i32 {
                let buf = self.slots[i].buf;
                let w = if self.o.fixed {
                    opcode::WriteFixed::new(types::Fd(dfd), buf, len, i as u16)
                        .offset(off).build()
                } else {
                    opcode::Write::new(types::Fd(dfd), buf, len).offset(off)
                        .build()
                };
                // Safety: as in push_chunk; the read into buf is done.
                let w = w.user_data((i as u64) << 1 | 1);
                unsafe { self.ring.submission().push(&w).expect("SQ full") };
                return Ok(false);
            }
            if self.o.mode != Mode::Unlinked || res == len as i32 {
                return Ok(false); // the linked write's CQE comes next
            }
        } else if res == len as i32 {
            return Ok(true);
        }
        // A short or failed read cancels its linked write (-ECANCELED);
        // a short write leaves a hole. Redo the chunk the plain way.
        if res < 0 && res != -libc::ECANCELED && res != -libc::EAGAIN {
            return Err(io::Error::from_raw_os_error(-res));
        }
        if self.o.mode == Mode::Splice {
            drain_pipe(self.slots[i].pipe[0], self.slots[i].got.max(0))?;
        }
        self.fallbacks += 1;
        sync_copy(s, d, self.slots[i].buf, off, len as usize)?;
        Ok(true)
    }
}

/// Copy n bytes at off with pread/pwrite through buf (which is aligned,
/// so this works on O_DIRECT descriptors too).
fn sync_copy(s: &File, d: &File, buf: *mut u8, off: u64, n: usize)
    -> io::Result<()> {
    let mut done = 0;
    while done < n {
        let at = (off + done as u64) as i64;
        // Safety: buf holds at least bs >= n bytes and no SQE uses it now.
        let r = unsafe {
            libc::pread(s.as_raw_fd(), buf.cast(), n - done, at)
        };
        if r <= 0 {
            return Err(io::Error::last_os_error());
        }
        let mut w = 0;
        while w < r as usize {
            // Safety: as above.
            let k = unsafe {
                libc::pwrite(d.as_raw_fd(), buf.add(w).cast(), r as usize - w,
                             at + w as i64)
            };
            if k <= 0 {
                return Err(io::Error::last_os_error());
            }
            w += k as usize;
        }
        done += r as usize;
    }
    Ok(())
}

fn make_pipe(size: usize) -> io::Result<[RawFd; 2]> {
    let mut p = [-1; 2];
    // Safety: p has room for the two descriptors pipe2 returns.
    if unsafe { libc::pipe2(p.as_mut_ptr(), libc::O_CLOEXEC) } < 0 {
        return Err(io::Error::last_os_error());
    }
    // A pipe holds 64 KiB by default; a chunk must fit in it whole.
    // Safety: fcntl on a descriptor we just made.
    if unsafe { libc::fcntl(p[1], libc::F_SETPIPE_SZ, size as i32) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(p)
}

fn drain_pipe(fd: RawFd, mut n: i32) -> io::Result<()> {
    let mut junk = vec![0u8; 65536];
    while n > 0 {
        // Safety: junk is a live buffer of the length we pass.
        let r = unsafe {
            libc::read(fd, junk.as_mut_ptr().cast(), junk.len().min(n as usize))
        };
        if r <= 0 {
            return Err(io::Error::last_os_error());
        }
        n -= r as i32;
    }
    Ok(())
}
