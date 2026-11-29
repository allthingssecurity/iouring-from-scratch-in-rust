//! Start a read on a socket nobody writes to, give up after 100 ms, and see
//! what monoio does with the read and its buffer.
use monoio::io::AsyncReadRent;
use monoio::net::{TcpListener, TcpStream};
use monoio::time::{sleep, timeout};
use std::time::Duration;

fn main() -> std::io::Result<()> {
    let mut rt = monoio::RuntimeBuilder::<monoio::IoUringDriver>::new()
        .enable_timer()
        .build()?;
    rt.block_on(async {
        let l = TcpListener::bind("127.0.0.1:0")?;
        let mut c = TcpStream::connect(l.local_addr()?).await?;
        let _quiet = l.accept().await?; // the other end, which never sends
        let read = c.read(vec![0u8; 4096]);
        match timeout(Duration::from_millis(100), read).await {
            Ok((res, _buf)) => println!("read returned {res:?}"),
            Err(_) => println!("timeout: the read future is dropped"),
        }
        sleep(Duration::from_millis(100)).await;
        println!("leaving the runtime");
        Ok(())
    })
}
