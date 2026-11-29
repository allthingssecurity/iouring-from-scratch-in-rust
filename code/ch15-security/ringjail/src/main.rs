//! Start a program with an io_uring allowlist on it (Linux 7.0's per-task
//! restrictions: io_uring_register with fd -1 and IORING_REGISTER_
//! RESTRICTIONS). Every ring the program, or a child of it, creates from
//! then on may carry only the listed opcodes. It is to io_uring what the
//! seccomp filter in ringfetch is to system calls.
//! Usage: ringjail PROGRAM [ARGS...]
use io_uring::opcode;
use std::{env, ffi::CString, io, mem, ptr};

const IORING_REGISTER_RESTRICTIONS: libc::c_uint = 11;
const IORING_RESTRICTION_SQE_OP: u16 = 1;
const IORING_RESTRICTION_SQE_FLAGS_ALLOWED: u16 = 2;

/// struct io_uring_restriction: 16 bytes.
#[repr(C)]
#[derive(Clone, Copy)]
struct Rule {
    opcode: u16,
    arg: u8, // sqe_op or sqe_flags
    resv: u8,
    resv2: [u32; 3],
}

/// struct io_uring_task_restriction with room for our rules after it.
#[repr(C)]
struct TaskRules {
    flags: u16,
    nr_res: u16,
    resv: [u32; 3],
    rules: [Rule; 8],
}

fn main() -> io::Result<()> {
    let args: Vec<CString> = env::args().skip(1)
        .map(|a| CString::new(a).unwrap()).collect();
    assert!(!args.is_empty(), "usage: ringjail PROGRAM [ARGS...]");
    let allow = [opcode::Nop::CODE, opcode::Read::CODE, opcode::Write::CODE,
                 opcode::Recv::CODE, opcode::Send::CODE, opcode::Close::CODE];
    let rule = |opcode, arg| Rule { opcode, arg, resv: 0, resv2: [0; 3] };
    // Safety: TaskRules is plain data; all zero is valid.
    let mut t: TaskRules = unsafe { mem::zeroed() };
    for (i, op) in allow.iter().enumerate() {
        t.rules[i] = rule(IORING_RESTRICTION_SQE_OP, *op);
    }
    // Any SQE flag is fine; what we fence is the opcode.
    t.rules[allow.len()] = rule(IORING_RESTRICTION_SQE_FLAGS_ALLOWED, 0x7f);
    t.nr_res = allow.len() as u16 + 1;
    // Safety: plain syscalls; t outlives the register call, which copies it.
    unsafe {
        // Unprivileged callers must give up gaining privileges first,
        // the same rule as for seccomp filters.
        if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 {
            return Err(io::Error::last_os_error());
        }
        let r = libc::syscall(libc::SYS_io_uring_register, -1,
            IORING_REGISTER_RESTRICTIONS, &t as *const TaskRules, 1);
        if r < 0 {
            return Err(io::Error::last_os_error());
        }
    }
    println!("ringjail: io_uring opcodes allowed: NOP READ WRITE RECV SEND \
               CLOSE");
    let mut argv: Vec<*const libc::c_char> =
        args.iter().map(|a| a.as_ptr()).collect();
    argv.push(ptr::null());
    // Safety: argv is a NULL-terminated array of live C strings.
    unsafe { libc::execvp(argv[0], argv.as_ptr()) };
    Err(io::Error::last_os_error())
}
