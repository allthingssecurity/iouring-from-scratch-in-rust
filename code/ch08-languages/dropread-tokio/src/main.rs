//! Start a read on a socket nobody writes to, give up after 100 ms, and see
//! what tokio-uring does with the read and its buffer.
use std::time::Duration;
use tokio::time::{sleep, timeout};
use tokio_uring::net::{TcpListener, TcpStream};

fn main() -> std::io::Result<()> {
    tokio_uring::start(async {
        let l = TcpListener::bind("127.0.0.1:0".parse().unwrap())?;
        let c = TcpStream::connect(l.local_addr()?).await?;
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
