//! rawring: an io_uring with nothing but the libc crate.
//!
//! The structs below copy the kernel's include/uapi/linux/io_uring.h.
//! `rawring layout` prints their sizes and offsets so we can compare them
//! with the C header (`ringlayout`, built from layout.c).
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::ptr;
use std::sync::atomic::{AtomicU32, Ordering};

pub const IORING_OFF_SQ_RING: i64 = 0;
pub const IORING_OFF_CQ_RING: i64 = 0x8000000;
pub const IORING_OFF_SQES: i64 = 0x10000000;

pub const IORING_SETUP_CQSIZE: u32 = 1 << 3;
pub const IORING_FEAT_SINGLE_MMAP: u32 = 1 << 0;
pub const IORING_FEAT_NODROP: u32 = 1 << 1;
pub const IORING_ENTER_GETEVENTS: u32 = 1 << 0;
pub const IORING_SQ_CQ_OVERFLOW: u32 = 1 << 1;

pub const IORING_OP_NOP: u8 = 0;
pub const IORING_OP_TIMEOUT: u8 = 11;
pub const IORING_OP_ASYNC_CANCEL: u8 = 14;
pub const IORING_OP_READ: u8 = 22;
pub const IORING_OP_WRITE: u8 = 23;

pub const IORING_ASYNC_CANCEL_ANY: u32 = 1 << 2;
pub const RWF_NOWAIT: u32 = 0x08;

#[repr(C)]
#[derive(Debug, Default, Clone, Copy)]
pub struct SqringOffsets {
    pub head: u32,
    pub tail: u32,
    pub ring_mask: u32,
    pub ring_entries: u32,
    pub flags: u32,
    pub dropped: u32,
    pub array: u32,
    pub resv1: u32,
    pub user_addr: u64,
}

#[repr(C)]
#[derive(Debug, Default, Clone, Copy)]
pub struct CqringOffsets {
    pub head: u32,
    pub tail: u32,
    pub ring_mask: u32,
    pub ring_entries: u32,
    pub overflow: u32,
    pub cqes: u32,
    pub flags: u32,
    pub resv1: u32,
    pub user_addr: u64,
}

/// What we pass to io_uring_setup, and what the kernel fills in.
#[repr(C)]
#[derive(Debug, Default, Clone, Copy)]
pub struct Params {
    pub sq_entries: u32,
    pub cq_entries: u32,
    pub flags: u32,
    pub sq_thread_cpu: u32,
    pub sq_thread_idle: u32,
    pub features: u32,
    pub wq_fd: u32,
    pub resv: [u32; 3],
    pub sq_off: SqringOffsets,
    pub cq_off: CqringOffsets,
}

/// One submission queue entry. The C struct is mostly unions; we keep
/// the names of the members a read or a write uses.
#[repr(C)]
#[derive(Debug, Default, Clone, Copy)]
pub struct Sqe {
    pub opcode: u8,
    pub flags: u8,
    pub ioprio: u16,
    pub fd: i32,
    pub off: u64,
    pub addr: u64,
    pub len: u32,
    pub op_flags: u32, // rw_flags, timeout_flags, cancel_flags...
    pub user_data: u64,
    pub buf_index: u16,
    pub personality: u16,
    pub splice_fd_in: i32,
    pub addr3: u64,
    pub pad2: u64,
}

/// One completion queue entry.
#[repr(C)]
#[derive(Debug, Default, Clone, Copy)]
pub struct Cqe {
    pub user_data: u64,
    pub res: i32,
    pub flags: u32,
}

// If these fail, the build fails: our structs must match the kernel's.
const _: () = assert!(std::mem::size_of::<Sqe>() == 64);
const _: () = assert!(std::mem::size_of::<Cqe>() == 16);
const _: () = assert!(std::mem::size_of::<Params>() == 120);

/// A region we mmap'ed; unmapped on drop.
struct Map {
    ptr: *mut u8,
    len: usize,
}

impl Map {
    fn new(fd: RawFd, len: usize, offset: i64) -> io::Result<Map> {
        // Safety: a fresh shared mapping of the ring fd; nothing else
        // in this process refers to this address range yet.
        let ptr = unsafe {
            libc::mmap(
                ptr::null_mut(),
                len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED | libc::MAP_POPULATE,
                fd,
                offset,
            )
        };
        if ptr == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        Ok(Map { ptr: ptr.cast(), len })
    }

    /// A pointer `off` bytes into the mapping, as a T.
    fn at<T>(&self, off: u32) -> *mut T {
        assert!((off as usize) < self.len);
        // Safety: in bounds, checked above.
        unsafe { self.ptr.add(off as usize).cast() }
    }
}

impl Drop for Map {
    fn drop(&mut self) {
        // Safety: we mapped exactly this range in Map::new.
        unsafe { libc::munmap(self.ptr.cast(), self.len) };
    }
}

pub struct Ring {
    pub params: Params,
    // Field order matters for drop: unmap first, then close the fd.
    _rings: Map,
    _cq_map: Option<Map>, // only without IORING_FEAT_SINGLE_MMAP
    _sqe_map: Map,
    fd: OwnedFd,
    sq_head: *const AtomicU32,
    sq_tail: *const AtomicU32,
    sq_flags: *const AtomicU32,
    sq_mask: u32,
    sq_entries: u32,
    sqes: *mut Sqe,
    sqe_tail: u32, // SQEs we have filled; the kernel sees them on flush
    cq_head: *const AtomicU32,
    cq_tail: *const AtomicU32,
    cq_overflow: *const AtomicU32,
    cq_mask: u32,
    cqes: *const Cqe,
}

/// io_uring_setup(2). libc has the syscall number, not a wrapper.
pub fn io_uring_setup(entries: u32, p: &mut Params) -> io::Result<OwnedFd> {
    // Safety: p is a valid, writable io_uring_params for the kernel.
    let r = unsafe {
        libc::syscall(libc::SYS_io_uring_setup, entries, p as *mut Params)
    };
    if r < 0 {
        return Err(io::Error::last_os_error());
    }
    // Safety: the kernel just gave us this fd; nobody else owns it.
    Ok(unsafe { OwnedFd::from_raw_fd(r as RawFd) })
}

impl Ring {
    pub fn new(entries: u32) -> io::Result<Ring> {
        Ring::with_params(entries, Params::default())
    }

    pub fn with_params(entries: u32, mut p: Params) -> io::Result<Ring> {
        let fd = io_uring_setup(entries, &mut p)?;
        let raw = fd.as_raw_fd();
        // The SQ ring ends with the index array, the CQ ring with the CQEs.
        let sq_len = p.sq_off.array as usize + p.sq_entries as usize * 4;
        let cq_len = p.cq_off.cqes as usize
            + p.cq_entries as usize * std::mem::size_of::<Cqe>();
        let single = p.features & IORING_FEAT_SINGLE_MMAP != 0;
        let rings_len = if single { sq_len.max(cq_len) } else { sq_len };
        let rings = Map::new(raw, rings_len, IORING_OFF_SQ_RING)?;
        let cq_map = if single {
            None
        } else {
            Some(Map::new(raw, cq_len, IORING_OFF_CQ_RING)?)
        };
        let sqe_len = p.sq_entries as usize * std::mem::size_of::<Sqe>();
        let sqe_map = Map::new(raw, sqe_len, IORING_OFF_SQES)?;
        let cq = cq_map.as_ref().unwrap_or(&rings);
        let (so, co) = (p.sq_off, p.cq_off);
        // Safety: the kernel wrote the masks and the offsets; both maps
        // are live and as long as the kernel told us.
        let (sq_mask, cq_mask) = unsafe {
            (*rings.at::<u32>(so.ring_mask), *cq.at::<u32>(co.ring_mask))
        };
        // Fill the index array once: slot i of the array names SQE i.
        let array = rings.at::<u32>(so.array);
        for i in 0..p.sq_entries {
            // Safety: the array has sq_entries u32 slots.
            unsafe { *array.add(i as usize) = i };
        }
        Ok(Ring {
            sq_head: rings.at(so.head),
            sq_tail: rings.at(so.tail),
            sq_flags: rings.at(so.flags),
            sq_mask,
            sq_entries: p.sq_entries,
            sqes: sqe_map.at(0),
            sqe_tail: 0,
            cq_head: cq.at(co.head),
            cq_tail: cq.at(co.tail),
            cq_overflow: cq.at(co.overflow),
            cq_mask,
            cqes: cq.at(co.cqes),
            params: p,
            _rings: rings,
            _cq_map: cq_map,
            _sqe_map: sqe_map,
            fd,
        })
    }

    pub fn fd(&self) -> RawFd {
        self.fd.as_raw_fd()
    }

    /// A zeroed SQE to fill in, or None if the SQ is full.
    pub fn next_sqe(&mut self) -> Option<&mut Sqe> {
        // Acquire: once the kernel moved head past a slot, it has
        // finished reading that SQE and we may reuse it.
        let head = unsafe { (*self.sq_head).load(Ordering::Acquire) };
        if self.sqe_tail.wrapping_sub(head) == self.sq_entries {
            return None;
        }
        let idx = (self.sqe_tail & self.sq_mask) as usize;
        self.sqe_tail = self.sqe_tail.wrapping_add(1);
        // Safety: idx < sq_entries, and the kernel does not read this
        // slot until we publish a tail that covers it (in flush).
        let sqe = unsafe { &mut *self.sqes.add(idx) };
        *sqe = Sqe::default();
        Some(sqe)
    }

    /// Publish the SQEs we filled; returns how many the kernel has not
    /// consumed yet (the `to_submit` for io_uring_enter).
    ///
    /// # Safety
    /// Every buffer an SQE points to must stay valid, and not be used
    /// by anyone else, until that SQE's CQE has been reaped.
    pub unsafe fn flush(&mut self) -> u32 {
        // Release: every write to the SQEs above happens-before the
        // kernel's acquire load of the tail that makes them visible.
        unsafe { (*self.sq_tail).store(self.sqe_tail, Ordering::Release) };
        let head = unsafe { (*self.sq_head).load(Ordering::Acquire) };
        self.sqe_tail.wrapping_sub(head)
    }

    /// io_uring_enter(2) with no signal mask.
    pub fn enter(&self, to_submit: u32, min_complete: u32, flags: u32)
        -> io::Result<u32> {
        // Safety: plain syscall on our ring fd; no pointers passed.
        let r = unsafe {
            libc::syscall(libc::SYS_io_uring_enter, self.fd(), to_submit,
                min_complete, flags, ptr::null::<u8>(), 0usize)
        };
        if r < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(r as u32)
    }

    /// Flush, then enter: submit everything and wait for `want` CQEs.
    ///
    /// # Safety
    /// As for [`Ring::flush`].
    pub unsafe fn submit_and_wait(&mut self, want: u32)
        -> io::Result<u32> {
        let n = self.flush();
        let flags = if want > 0 { IORING_ENTER_GETEVENTS } else { 0 };
        self.enter(n, want, flags)
    }

    /// Take one CQE off the ring, if there is one.
    pub fn reap(&mut self) -> Option<Cqe> {
        // Only we write the CQ head, so a relaxed load of it is enough.
        let head = unsafe { (*self.cq_head).load(Ordering::Relaxed) };
        // Acquire: the kernel's writes to the CQE happen-before its
        // release store of the tail we read here.
        let tail = unsafe { (*self.cq_tail).load(Ordering::Acquire) };
        if head == tail {
            return None;
        }
        let idx = (head & self.cq_mask) as usize;
        // Safety: idx < cq_entries; the kernel won't overwrite this slot
        // until our head store below says we are done with it.
        let cqe = unsafe { *self.cqes.add(idx) };
        // Release: our read of the CQE happens-before the kernel reuses
        // the slot.
        let next = head.wrapping_add(1);
        unsafe { (*self.cq_head).store(next, Ordering::Release) };
        Some(cqe)
    }

    /// The SQ ring's flags word (IORING_SQ_CQ_OVERFLOW and friends).
    pub fn sq_flags(&self) -> u32 {
        unsafe { (*self.sq_flags).load(Ordering::Relaxed) }
    }

    /// CQEs the kernel had to throw away (the ring's overflow counter).
    pub fn cq_overflow(&self) -> u32 {
        unsafe { (*self.cq_overflow).load(Ordering::Relaxed) }
    }

    /// CQEs waiting to be reaped.
    pub fn cq_ready(&self) -> u32 {
        let tail = unsafe { (*self.cq_tail).load(Ordering::Acquire) };
        let head = unsafe { (*self.cq_head).load(Ordering::Relaxed) };
        tail.wrapping_sub(head)
    }

    /// (sq head, sq tail, cq head, cq tail), for printing.
    pub fn indexes(&self) -> (u32, u32, u32, u32) {
        let l = |p: *const AtomicU32| unsafe { (*p).load(Ordering::Acquire) };
        (l(self.sq_head), l(self.sq_tail), l(self.cq_head), l(self.cq_tail))
    }

    /// The SQE in slot `idx`, as the kernel will read it.
    pub fn sqe_bytes(&self, idx: u32) -> &[u8] {
        let i = (idx & self.sq_mask) as usize;
        // Safety: in bounds; we only read, and only our own slots.
        unsafe { std::slice::from_raw_parts(self.sqes.add(i).cast(), 64) }
    }

    /// The raw CQ tail, for chapter 3's spinbug experiment only.
    pub fn cq_tail_ptr(&self) -> *const u32 {
        self.cq_tail.cast()
    }
}

/// Fill an SQE for a read or write of `len` bytes at `off`.
pub fn prep_rw(sqe: &mut Sqe, op: u8, fd: RawFd, buf: *const u8,
    len: u32, off: u64, user_data: u64) {
    sqe.opcode = op;
    sqe.fd = fd;
    sqe.addr = buf as u64;
    sqe.len = len;
    sqe.off = off;
    sqe.user_data = user_data;
}

/// 16 bytes per line, offset first, like `xxd -g1`.
pub fn hexdump(bytes: &[u8]) -> String {
    let mut s = String::new();
    for (i, line) in bytes.chunks(16).enumerate() {
        s += &format!("{:04x} ", i * 16);
        for (j, b) in line.iter().enumerate() {
            s += if j == 8 { "  " } else { " " };
            s += &format!("{b:02x}");
        }
        s += "\n";
    }
    s
}
