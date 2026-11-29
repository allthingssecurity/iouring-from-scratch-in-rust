//! Start a read on a socket nobody writes to, give up after 100 ms, and see
//! what compio does with the read and its buffer.
use compio::io::AsyncRead;
use compio::net::{TcpListener, TcpStream};
use compio::time::{sleep, timeout};
use compio::BufResult;
use std::time::Duration;

#[compio::main]
async fn main() -> std::io::Result<()> {
    let l = TcpListener::bind("127.0.0.1:0").await?;
    let mut c = TcpStream::connect(l.local_addr()?).await?;
    let _quiet = l.accept().await?; // the other end, which never sends
    let read = c.read(vec![0u8; 4096]);
    match timeout(Duration::from_millis(100), read).await {
        Ok(BufResult(res, _buf)) => println!("read returned {res:?}"),
        Err(_) => println!("timeout: the read future is dropped"),
    }
    sleep(Duration::from_millis(100)).await;
    println!("leaving the runtime");
    Ok(())
}
