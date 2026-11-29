//! kvring's core: the part of a Redis-compatible server that has nothing to
//! do with I/O. `parse` takes bytes from a client and finds whole commands;
//! `Store::execute` runs one and appends the reply. Every server variant in
//! the book (threads, epoll, io_uring, our own runtime) shares this code, so
//! when two variants differ in speed, the difference is their I/O.
use std::collections::HashMap;
use std::sync::Mutex;

/// One parsed command: its arguments, e.g. [b"SET", b"k", b"v"].
pub type Command = Vec<Vec<u8>>;

/// Find one complete command at the start of `buf`.
/// Ok(Some((cmd, n))): a command that used the first n bytes.
/// Ok(None): not enough bytes yet; read more and call again.
/// Err: the client sent something that isn't RESP.
pub fn parse(buf: &[u8]) -> Result<Option<(Command, usize)>, &'static str> {
    if buf.is_empty() {
        return Ok(None);
    }
    if buf[0] != b'*' {
        return parse_inline(buf); // "PING\r\n", as typed in telnet
    }
    let Some((count, mut pos)) = number(buf, 1)? else { return Ok(None) };
    let mut args = Vec::with_capacity(count);
    for _ in 0..count {
        if pos >= buf.len() {
            return Ok(None);
        }
        if buf[pos] != b'$' {
            return Err("expected '$'");
        }
        let Some((len, start)) = number(buf, pos + 1)? else {
            return Ok(None);
        };
        if buf.len() < start + len + 2 {
            return Ok(None);
        }
        args.push(buf[start..start + len].to_vec());
        pos = start + len + 2; // skip the bulk string and its \r\n
    }
    Ok(Some((args, pos)))
}

/// Read a decimal number that ends in \r\n, starting at `at`.
fn number(buf: &[u8], at: usize) -> Result<Option<(usize, usize)>, &'static str> {
    let Some(end) = find_crlf(buf, at) else { return Ok(None) };
    let text = std::str::from_utf8(&buf[at..end]).map_err(|_| "bad number")?;
    let n = text.parse().map_err(|_| "bad number")?;
    Ok(Some((n, end + 2)))
}

fn find_crlf(buf: &[u8], from: usize) -> Option<usize> {
    (from..buf.len().saturating_sub(1)).find(|&i| &buf[i..i + 2] == b"\r\n")
}

fn parse_inline(buf: &[u8]) -> Result<Option<(Command, usize)>, &'static str> {
    let Some(end) = find_crlf(buf, 0) else { return Ok(None) };
    let args = buf[..end]
        .split(|&b| b == b' ')
        .filter(|w| !w.is_empty())
        .map(|w| w.to_vec())
        .collect();
    Ok(Some((args, end + 2)))
}

/// The data. One lock for the whole map is the simplest thing that is
/// correct; chapter 11 shards it, one shard per thread.
#[derive(Default)]
pub struct Store {
    map: Mutex<HashMap<Vec<u8>, Vec<u8>>>,
}

impl Store {
    /// Run one command, append its RESP reply to `out`. Returns true when
    /// the command changes data (SET, DEL, INCR, FLUSHALL), which is what an
    /// append-only log has to record (chapters 7 and 12).
    pub fn execute(&self, cmd: &Command, out: &mut Vec<u8>) -> bool {
        let Some(name) = cmd.first() else {
            out.extend_from_slice(b"-ERR empty command\r\n");
            return false;
        };
        let mut map = self.map.lock().unwrap();
        match (name.to_ascii_uppercase().as_slice(), cmd.len()) {
            (b"PING", 1) => out.extend_from_slice(b"+PONG\r\n"),
            (b"GET", 2) => bulk(out, map.get(&cmd[1]).map(|v| v.as_slice())),
            (b"SET", n) if n >= 3 => {
                map.insert(cmd[1].clone(), cmd[2].clone());
                out.extend_from_slice(b"+OK\r\n");
                return true;
            }
            (b"DEL", n) if n >= 2 => {
                let gone = cmd[1..].iter().filter(|k| map.remove(*k).is_some());
                int(out, gone.count() as i64);
                return true;
            }
            (b"INCR", 2) => {
                let old = map.get(&cmd[1]).map_or(Some(0), |v| {
                    std::str::from_utf8(v).ok()?.parse::<i64>().ok()
                });
                match old {
                    Some(n) => {
                        map.insert(cmd[1].clone(), (n + 1).to_string().into());
                        int(out, n + 1);
                        return true;
                    }
                    None => out.extend_from_slice(
                        b"-ERR value is not an integer or out of range\r\n",
                    ),
                }
            }
            (b"MGET", n) if n >= 2 => {
                out.extend_from_slice(format!("*{}\r\n", n - 1).as_bytes());
                for k in &cmd[1..] {
                    bulk(out, map.get(k).map(|v| v.as_slice()));
                }
            }
            (b"EXISTS", 2) => int(out, map.contains_key(&cmd[1]) as i64),
            (b"DBSIZE", 1) => int(out, map.len() as i64),
            (b"FLUSHALL", _) => {
                map.clear();
                out.extend_from_slice(b"+OK\r\n");
                return true;
            }
            // redis-benchmark asks for CONFIG GET save and appendonly at
            // start: answer with the name and an empty value.
            (b"CONFIG", 3) => {
                out.extend_from_slice(b"*2\r\n");
                bulk(out, Some(&cmd[2]));
                bulk(out, Some(b""));
            }
            // redis-cli asks for COMMAND DOCS: an empty array will do.
            (b"COMMAND", _) => out.extend_from_slice(b"*0\r\n"),
            _ => out.extend_from_slice(b"-ERR unknown command\r\n"),
        }
        false
    }
}

fn bulk(out: &mut Vec<u8>, v: Option<&[u8]>) {
    match v {
        Some(v) => {
            out.extend_from_slice(format!("${}\r\n", v.len()).as_bytes());
            out.extend_from_slice(v);
            out.extend_from_slice(b"\r\n");
        }
        None => out.extend_from_slice(b"$-1\r\n"),
    }
}

fn int(out: &mut Vec<u8>, n: i64) {
    out.extend_from_slice(format!(":{n}\r\n").as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_resp_and_partial_input() {
        let msg = b"*3\r\n$3\r\nSET\r\n$1\r\nk\r\n$2\r\nv1\r\n";
        let (cmd, n) = parse(msg).unwrap().unwrap();
        assert_eq!(cmd, vec![b"SET".to_vec(), b"k".to_vec(), b"v1".to_vec()]);
        assert_eq!(n, msg.len());
        for cut in 0..msg.len() {
            assert!(parse(&msg[..cut]).unwrap().is_none(), "cut at {cut}");
        }
    }

    #[test]
    fn executes_commands() {
        let s = Store::default();
        let mut out = Vec::new();
        let cmd = |a: &[&str]| a.iter().map(|x| x.as_bytes().to_vec()).collect();
        s.execute(&cmd(&["SET", "a", "1"]), &mut out);
        s.execute(&cmd(&["INCR", "a"]), &mut out);
        s.execute(&cmd(&["GET", "a"]), &mut out);
        s.execute(&cmd(&["GET", "nope"]), &mut out);
        assert_eq!(out, b"+OK\r\n:2\r\n$1\r\n2\r\n$-1\r\n");
    }
}
