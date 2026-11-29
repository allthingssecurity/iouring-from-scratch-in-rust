//! A provided buffer ring (IORING_REGISTER_PBUF_RING, kernel 5.19): a ring
//! of buffer addresses that we fill and the kernel takes from. A receive
//! that finds data picks the next buffer itself, so 5,000 idle clients
//! need no buffer each, only the ones with data in flight do.
use io_uring::types::BufRingEntry;
use io_uring::IoUring;
use std::sync::atomic::{AtomicU16, Ordering};

pub struct BufRing {
    ring: *mut BufRingEntry, // `count` entries, page-aligned, shared
    mem: Vec<u8>,            // the buffers themselves, `size` bytes each
    size: usize,
    count: u16,
    tail: u16, // our copy; the kernel sees it when we publish()
}

impl BufRing {
    /// Register `count` buffers of `size` bytes as buffer group `bgid`.
    pub fn new(uring: &IoUring, bgid: u16, count: u16, size: usize)
        -> std::io::Result<BufRing> {
        assert!(count.is_power_of_two());
        let bytes = count as usize * std::mem::size_of::<BufRingEntry>();
        // Safety: a fresh anonymous mapping; the kernel wants the ring
        // page-aligned, which mmap gives. It lives until the process ends.
        let ring = unsafe {
            let p = libc::mmap(std::ptr::null_mut(), bytes,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS, -1, 0);
            if p == libc::MAP_FAILED {
                return Err(std::io::Error::last_os_error());
            }
            p as *mut BufRingEntry
        };
        let mut br = BufRing { ring, mem: vec![0; count as usize * size],
            size, count, tail: 0 };
        // Safety: the ring and the buffers stay alive (and in place: `mem`
        // is never resized) for as long as the io_uring instance.
        unsafe {
            uring.submitter()
                .register_buf_ring_with_flags(ring as u64, count, bgid, 0)?;
        }
        for bid in 0..count {
            br.push(bid);
        }
        br.publish();
        Ok(br)
    }

    /// The bytes the kernel put in buffer `bid`.
    pub fn get(&self, bid: u16, len: usize) -> &[u8] {
        let start = bid as usize * self.size;
        &self.mem[start..start + len]
    }

    /// Hand buffer `bid` back (visible to the kernel after publish()).
    pub fn push(&mut self, bid: u16) {
        let slot = (self.tail & (self.count - 1)) as usize;
        // Safety: slot < count, inside the mapping; the kernel only reads
        // entries between its head and the tail we have published.
        let e = unsafe { &mut *self.ring.add(slot) };
        e.set_addr(self.mem.as_ptr() as u64 + bid as u64 * self.size as u64);
        e.set_len(self.size as u32);
        e.set_bid(bid);
        self.tail = self.tail.wrapping_add(1);
    }

    /// Make every pushed buffer visible to the kernel: one release store of
    /// the tail, so the kernel never sees the tail before the entries.
    pub fn publish(&self) {
        // Safety: the tail field of entry 0 is a u16 the kernel reads.
        unsafe {
            let tail = BufRingEntry::tail(self.ring) as *const AtomicU16;
            (*tail).store(self.tail, Ordering::Release);
        }
    }
}
