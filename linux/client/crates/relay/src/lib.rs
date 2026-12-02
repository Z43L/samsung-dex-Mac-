//! Relay core (Phase 5a) — see `linux/RELAY-DESIGN.md`.
//!
//! The relay is a dumb pipe: clients announce `HELLO <code> <role>`
//! (role = `phone` or `pc`), the server pairs the two sides sharing a
//! code and then copies bytes verbatim in both directions. It never
//! parses protocol v1. Video and control travel as two pairs whose
//! codes derive from one user-visible base code (see `channel_code`).
//!
//! The HELLO line is read byte-by-byte from the socket on purpose:
//! no buffered reader can swallow payload bytes that a client
//! pipelines right after its HELLO.

pub mod ws;

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    Phone,
    Pc,
}

impl Role {
    pub fn parse(s: &str) -> Option<Role> {
        match s {
            "phone" => Some(Role::Phone),
            "pc" => Some(Role::Pc),
            _ => None,
        }
    }
    fn opposite(self) -> Role {
        match self {
            Role::Phone => Role::Pc,
            Role::Pc => Role::Phone,
        }
    }
}

/// Channel codes: the user-visible base code is 6 digits; the video
/// channel registers as `<base>v`, control as `<base>c`.
pub fn channel_code(base: &str, channel: char) -> String {
    format!("{base}{channel}")
}

type Waiting = Arc<Mutex<HashMap<String, (Role, TcpStream)>>>;

/// Serve forever on an already-bound listener (tests bind port 0).
pub fn serve(listener: TcpListener) {
    let waiting: Waiting = Arc::new(Mutex::new(HashMap::new()));
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let waiting = waiting.clone();
        thread::spawn(move || {
            let _ = handle(stream, waiting);
        });
    }
}

fn read_hello(stream: &mut TcpStream) -> std::io::Result<String> {
    let mut line = Vec::with_capacity(32);
    let mut byte = [0u8; 1];
    loop {
        let n = stream.read(&mut byte)?;
        if n == 0 || byte[0] == b'\n' {
            break;
        }
        line.push(byte[0]);
        if line.len() > 128 {
            break;
        }
    }
    Ok(String::from_utf8_lossy(&line).trim().to_string())
}

fn handle(mut stream: TcpStream, waiting: Waiting) -> std::io::Result<()> {
    let _ = stream.set_nodelay(true);
    let hello = read_hello(&mut stream)?;
    let parts: Vec<&str> = hello.split_whitespace().collect();
    if parts.len() != 3 || parts[0] != "HELLO" {
        let _ = stream.write_all(b"ERR expected: HELLO <code> <phone|pc>\n");
        return Ok(());
    }
    let code = parts[1].to_string();
    let Some(role) = Role::parse(parts[2]) else {
        let _ = stream.write_all(b"ERR bad role\n");
        return Ok(());
    };

    let partner: Option<TcpStream> = {
        let mut map = waiting.lock().unwrap();
        match map.remove(&code) {
            Some((prole, pstream)) if prole == role.opposite() => Some(pstream),
            Some(existing) => {
                // Same role already waiting on this code: keep the
                // original, reject the newcomer.
                map.insert(code.clone(), existing);
                let _ = stream.write_all(b"ERR code busy with same role\n");
                return Ok(());
            }
            None => {
                map.insert(code.clone(), (role, stream));
                return Ok(()); // parked; the partner's thread will pipe
            }
        }
    };

    if let Some(mut partner_stream) = partner {
        let _ = stream.write_all(b"PAIRED\n");
        let _ = partner_stream.write_all(b"PAIRED\n");
        pipe_both_ways(stream, partner_stream);
    }
    Ok(())
}

/// Copy bytes both ways until either side closes.
pub fn pipe_both_ways(a: TcpStream, b: TcpStream) {
    let mut a_read = match a.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    };
    let mut b_read = match b.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    };
    let mut a_write = a;
    let mut b_write = b;
    let t = thread::spawn(move || {
        let _ = std::io::copy(&mut a_read, &mut b_write);
        let _ = b_write.shutdown(std::net::Shutdown::Write);
    });
    let _ = std::io::copy(&mut b_read, &mut a_write);
    let _ = a_write.shutdown(std::net::Shutdown::Write);
    let _ = t.join();
}

/// Client helper: connect and register with a code+role, returning
/// the paired stream (after the server's `PAIRED` line). Used by the
/// tests today; the app/Android sides grow their own in Phase 5b
/// (WSS + proxy), keeping this exact pairing contract.
pub fn client_connect(addr: &str, code: &str, role: Role) -> std::io::Result<TcpStream> {
    let mut stream = TcpStream::connect(addr)?;
    let role_s = match role {
        Role::Phone => "phone",
        Role::Pc => "pc",
    };
    stream.write_all(format!("HELLO {code} {role_s}\n").as_bytes())?;
    let resp = read_hello(&mut stream)?;
    if resp != "PAIRED" {
        return Err(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            format!("relay said: {resp}"),
        ));
    }
    Ok(stream)
}
