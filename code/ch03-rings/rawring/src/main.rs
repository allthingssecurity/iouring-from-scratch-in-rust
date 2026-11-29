//! Set up a ring by hand, read a file through it, then send a NOP.
//! `rawring layout` prints our struct layout to compare with C's.
use rawring::*;
use std::mem::{offset_of, size_of};
use std::os::fd::AsRawFd;
use std::{env, fs::File, io};

const FEATURES: [&str; 18] = [
    "SINGLE_MMAP", "NODROP", "SUBMIT_STABLE", "RW_CUR_POS",
    "CUR_PERSONALITY", "FAST_POLL", "POLL_32BITS", "SQPOLL_NONFIXED",
    "EXT_ARG", "NATIVE_WORKERS", "RSRC_TAGS", "CQE_SKIP", "LINKED_FILE",
    "REG_REG_RING", "RECVSEND_BUNDLE", "MIN_TIMEOUT", "RW_ATTR",
    "NO_IOWAIT",
];

fn layout() {
    println!("sizeof io_uring_sqe {}", size_of::<Sqe>());
    println!("sizeof io_uring_cqe {}", size_of::<Cqe>());
    println!("sizeof io_uring_params {}", size_of::<Params>());
    println!("sizeof io_sqring_offsets {}", size_of::<SqringOffsets>());
    println!("sizeof io_cqring_offsets {}", size_of::<CqringOffsets>());
    macro_rules! off {
        ($t:ty, $c:literal, $($f:ident),+) => {
            $(println!("offsetof {}.{} {}", $c, stringify!($f),
                offset_of!($t, $f));)+
        };
    }
    off!(Sqe, "sqe", opcode, flags, ioprio, fd, off, addr, len, op_flags,
        user_data, buf_index, personality, splice_fd_in, addr3);
    off!(Cqe, "cqe", user_data, res, flags);
    off!(Params, "params", sq_entries, cq_entries, flags, features,
        wq_fd, sq_off, cq_off);
    println!("IORING_OP_READ {} IORING_OP_TIMEOUT {} \
        IORING_OP_ASYNC_CANCEL {} IORING_OFF_SQES 0x{:x}", IORING_OP_READ,
        IORING_OP_TIMEOUT, IORING_OP_ASYNC_CANCEL, IORING_OFF_SQES);
}

fn show_params(p: &Params) {
    let names: Vec<&str> = (0..32)
        .filter(|b| p.features & (1 << b) != 0)
        .map(|b| FEATURES.get(b).copied().unwrap_or("?"))
        .collect();
    println!("sq_entries {}, cq_entries {}", p.sq_entries, p.cq_entries);
    println!("features 0x{:x}: {}", p.features, names.join(" "));
    let s = p.sq_off;
    println!("sq_off: head {} tail {} ring_mask {} ring_entries {} \
        flags {} dropped {} array {}", s.head, s.tail, s.ring_mask,
        s.ring_entries, s.flags, s.dropped, s.array);
    let c = p.cq_off;
    println!("cq_off: head {} tail {} ring_mask {} ring_entries {} \
        overflow {} cqes {} flags {}", c.head, c.tail, c.ring_mask,
        c.ring_entries, c.overflow, c.cqes, c.flags);
}

fn show_indexes(ring: &Ring) {
    let (sh, st, ch, ct) = ring.indexes();
    println!("  sq head {sh} tail {st}, cq head {ch} tail {ct}");
}

fn main() -> io::Result<()> {
    let arg = env::args().nth(1).expect("usage: rawring FILE | layout");
    if arg == "layout" {
        layout();
        return Ok(());
    }
    let file = File::open(&arg)?;
    let mut ring = Ring::new(8)?;
    println!("io_uring_setup(8, &params) = fd {}", ring.fd());
    show_params(&ring.params);

    // Step 1: one read of the file's first 4 KiB, field by field.
    let mut buf = vec![0u8; 4096];
    let sqe = ring.next_sqe().expect("SQ full");
    sqe.opcode = IORING_OP_READ;
    sqe.fd = file.as_raw_fd();
    sqe.addr = buf.as_mut_ptr() as u64;
    sqe.len = buf.len() as u32;
    sqe.off = 0;
    sqe.user_data = 0x1001;
    println!("SQE 0 as the kernel will read it:");
    print!("{}", hexdump(ring.sqe_bytes(0)));
    show_indexes(&ring);
    // Safety: buf outlives the read: we wait for its CQE below.
    let to_submit = unsafe { ring.flush() };
    println!("after flush (tail published):");
    show_indexes(&ring);
    let n = ring.enter(to_submit, 1, IORING_ENTER_GETEVENTS)?;
    println!("io_uring_enter(fd, to_submit={to_submit}, min_complete=1, \
        GETEVENTS) = {n}");
    show_indexes(&ring);
    let cqe = ring.reap().expect("no CQE");
    println!("CQE: user_data 0x{:x} res {} flags {}",
        cqe.user_data, cqe.res, cqe.flags);
    let got = cqe.res.max(0) as usize;
    let first = String::from_utf8_lossy(&buf[..got.min(40)]);
    println!("  first bytes: {:?}", first);
    show_indexes(&ring);

    // Step 2: a NOP, the cheapest round trip through the rings.
    let sqe = ring.next_sqe().expect("SQ full");
    sqe.opcode = IORING_OP_NOP;
    sqe.user_data = 0x1002;
    // Safety: a NOP points at no memory.
    let n = unsafe { ring.submit_and_wait(1)? };
    let cqe = ring.reap().expect("no CQE");
    println!("NOP: enter = {n}, CQE user_data 0x{:x} res {}",
        cqe.user_data, cqe.res);
    show_indexes(&ring);
    Ok(())
}
