//! This program must not compile: it reads the buffer it gave away.
use ownring::OwnRing;
use std::fs::File;
use std::os::fd::AsFd;

fn main() -> std::io::Result<()> {
    let f = File::open("/etc/os-release")?;
    let mut ring = OwnRing::new(4, 8)?;
    let buf = vec![0u8; 4096];
    let _ticket = ring.read(f.as_fd(), buf, 0);
    println!("first byte: {}", buf[0]); // the kernel may be writing it
    drop(buf); // ...or freeing it under the kernel's feet
    Ok(())
}
