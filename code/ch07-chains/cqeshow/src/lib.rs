//! Print completions the same way in every chapter 7 demo: when each one
//! arrived, which request it answers, and its result as an errno name.
use io_uring::IoUring;
use std::time::Instant;

/// A CQE's result as the man pages write it: a count, or -ENAME.
pub fn errno(res: i32) -> String {
    if res >= 0 {
        return res.to_string();
    }
    let name = match -res {
        libc::ECANCELED => "ECANCELED",
        libc::ETIME => "ETIME",
        libc::EBADF => "EBADF",
        libc::ENOENT => "ENOENT",
        libc::EALREADY => "EALREADY",
        libc::EINTR => "EINTR",
        libc::EAGAIN => "EAGAIN",
        libc::EINVAL => "EINVAL",
        libc::ECONNREFUSED => "ECONNREFUSED",
        libc::ETIMEDOUT => "ETIMEDOUT",
        libc::ENETUNREACH => "ENETUNREACH",
        e => return format!("-{e}"),
    };
    format!("-{name}")
}

/// Wait for `n` completions and print them in the order they arrive.
/// The user_data of each request is its index in `names`.
pub fn reap(ring: &mut IoUring, n: usize, names: &[&str], t0: Instant)
    -> Vec<(u64, i32)> {
    let mut got = Vec::new();
    while got.len() < n {
        ring.submit_and_wait(1).expect("io_uring_enter");
        let batch: Vec<_> = ring
            .completion()
            .map(|c| (c.user_data(), c.result()))
            .collect();
        for &(ud, res) in &batch {
            let ms = t0.elapsed().as_secs_f64() * 1e3;
            let name = names.get(ud as usize).copied().unwrap_or("?");
            println!("  {ms:8.1} ms  {name:<22} {}", errno(res));
        }
        got.extend(batch);
    }
    got
}
