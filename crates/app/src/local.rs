//! Talks to the translation engine on this PC. This is the app's only network code, and it can only reach 127.0.0.1.

use std::io::{BufRead, BufReader, Error, ErrorKind, Read, Result, Write};
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream};
use std::time::Duration;
use windows::Win32::NetworkManagement::IpHelper::{GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER};
use windows::Win32::Networking::WinSock::AF_INET;

/// A port nothing else is using.
pub fn free_port() -> Result<u16> {
    Ok(TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?.local_addr()?.port())
}

/// Which program answers on this port, by its process number.
pub fn owner(port: u16) -> Option<u32> {
    let mut size = 0u32;
    let mut b: Vec<u32> = vec![];
    // The list can grow between asking for its size and reading it.
    for _ in 0..5 {
        let to = (!b.is_empty()).then_some(b.as_mut_ptr() as _);
        if unsafe { GetExtendedTcpTable(to, &mut size, false, AF_INET.0 as u32, TCP_TABLE_OWNER_PID_LISTENER, 0) } == 0 && to.is_some() {
            const ROW: usize = size_of::<MIB_TCPROW_OWNER_PID>() / 4;
            let rows = b.get(1..1 + *b.first()? as usize * ROW)?.chunks_exact(ROW);
            // State, address, port with its two bytes swapped, the other side's address and port, process.
            let here = u32::from(Ipv4Addr::LOCALHOST).to_be();
            return rows.filter(|r| r[1] == here && (r[2] as u16).to_be() == port).map(|r| r[5]).next();
        }
        b = vec![0; size as usize / 4 + 64];
        size = b.len() as u32 * 4;
    }
    None
}

fn open(port: u16, wait: Duration) -> Result<TcpStream> {
    let s = TcpStream::connect_timeout(&SocketAddrV4::new(Ipv4Addr::LOCALHOST, port).into(), Duration::from_secs(2))?;
    s.set_read_timeout(Some(wait))?;
    s.set_nodelay(true)?;
    Ok(s)
}

/// Send a request and hand back each line of the answer as it arrives. Return `false` from `line` to stop early.
pub fn ask(port: u16, key: &str, method: &str, path: &str, body: &str, wait: Duration, mut line: impl FnMut(&str) -> bool) -> Result<u16> {
    let mut s = open(port, wait)?;
    write!(
        s,
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {key}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )?;
    let mut r = BufReader::new(s);
    let mut h = String::new();
    r.read_line(&mut h)?;
    let status = h.split(' ').nth(1).and_then(|c| c.parse().ok()).ok_or_else(|| Error::new(ErrorKind::InvalidData, "bad answer"))?;
    let (mut chunked, mut length) = (false, None);
    loop {
        h.clear();
        if r.read_line(&mut h)? == 0 || h.trim().is_empty() {
            break;
        }
        let l = h.to_ascii_lowercase();
        chunked |= l.starts_with("transfer-encoding:") && l.contains("chunked");
        if let Some(v) = l.strip_prefix("content-length:") {
            length = v.trim().parse::<usize>().ok();
        }
    }
    let mut held: Vec<u8> = Vec::new();
    let mut feed = |held: &mut Vec<u8>, end: bool| -> bool {
        while let Some(i) = held.iter().position(|&b| b == b'\n') {
            let l: Vec<u8> = held.drain(..=i).collect();
            if !line(String::from_utf8_lossy(&l).trim_end()) {
                return false;
            }
        }
        if end && !held.is_empty() {
            return line(String::from_utf8_lossy(held).trim_end());
        }
        true
    };
    if chunked {
        loop {
            h.clear();
            // The last piece says that it's the last. Without it something broke off.
            if r.read_line(&mut h)? == 0 {
                return Err(ErrorKind::UnexpectedEof.into());
            }
            let n = usize::from_str_radix(h.trim().split(';').next().unwrap_or("0"), 16).unwrap_or(0);
            if n == 0 {
                break;
            }
            let at = held.len();
            held.resize(at + n, 0);
            r.read_exact(&mut held[at..])?;
            r.read_exact(&mut [0; 2])?;
            if !feed(&mut held, false) {
                return Ok(status);
            }
        }
    } else {
        match length {
            Some(n) => {
                held.resize(n, 0);
                r.read_exact(&mut held)?;
            }
            None => {
                r.read_to_end(&mut held)?;
            }
        }
    }
    feed(&mut held, true);
    Ok(status)
}

pub fn base64(b: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut o = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            o.push(if i <= c.len() { T[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    o
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_is_right() {
        assert_eq!(super::base64(b"Man"), "TWFu");
        assert_eq!(super::base64(b"Ma"), "TWE=");
        assert_eq!(super::base64(b"M"), "TQ==");
    }

    #[test]
    fn a_port_is_known_to_belong_to_this_program() {
        let l = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = l.local_addr().unwrap().port();
        assert_eq!(super::owner(port), Some(std::process::id()));
        drop(l);
        assert_eq!(super::owner(port), None);
    }

    /// What's heard when the engine says this and then closes the connection.
    fn heard(answer: &'static str) -> std::io::Result<Vec<String>> {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = l.local_addr().unwrap().port();
        let t = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            // Closing it with something unread would be an error at the other end.
            let mut asked = Vec::new();
            while !asked.ends_with(b"\r\n\r\n") {
                let mut b = [0; 512];
                let n = s.read(&mut b).unwrap();
                asked.extend(&b[..n]);
            }
            s.write_all(answer.as_bytes()).unwrap();
        });
        let mut v = Vec::new();
        let r = super::ask(port, "", "GET", "/", "", std::time::Duration::from_secs(5), |l| {
            v.push(l.to_string());
            true
        });
        t.join().unwrap();
        r.map(|_| v)
    }

    #[test]
    fn an_answer_that_breaks_off_is_an_error() {
        const HEAD: &str = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n";
        let (whole, cut) = (format!("{HEAD}3\r\none\r\n4\r\n\ntwo\r\n0\r\n\r\n"), format!("{HEAD}3\r\none\r\n"));
        assert_eq!(heard(whole.leak()).unwrap(), ["one", "two"]);
        assert!(heard(cut.leak()).is_err());
        assert!(heard("HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\none").is_err());
    }
}
