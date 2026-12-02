//! WebSocket transport for the relay (Phase 5b).
//!
//! Same pairing contract as the TCP core (`HELLO <code> <role>` as
//! the first text message, `PAIRED` in reply), but over WebSocket so
//! the relay can sit behind a TLS-terminating free tunnel
//! (Cloudflare Tunnel / Tailscale Funnel): the relay itself only ever
//! sees plain WS on localhost, the tunnel provides wss:// to the
//! world. After pairing, messages are forwarded verbatim (binary
//! stays binary); the relay still never parses protocol v1.

use crate::Role;
use std::collections::HashMap;
use std::io::ErrorKind;
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use tungstenite::{Message, WebSocket};

type Ws = WebSocket<TcpStream>;
type WaitingWs = Arc<Mutex<HashMap<String, (Role, Ws)>>>;

/// Serve WebSocket clients forever on an already-bound listener.
pub fn serve_ws(listener: TcpListener) {
    let waiting: WaitingWs = Arc::new(Mutex::new(HashMap::new()));
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let waiting = waiting.clone();
        thread::spawn(move || {
            let _ = handle_ws(stream, waiting);
        });
    }
}

fn handle_ws(stream: TcpStream, waiting: WaitingWs) -> Result<(), Box<dyn std::error::Error>> {
    let _ = stream.set_nodelay(true);
    let mut ws = tungstenite::accept(stream)?;
    // First message must be the HELLO text.
    let hello = match ws.read()? {
        Message::Text(t) => t.to_string(),
        _ => {
            let _ = ws.send(Message::Text("ERR expected HELLO text".into()));
            return Ok(());
        }
    };
    let parts: Vec<&str> = hello.split_whitespace().collect();
    if parts.len() != 3 || parts[0] != "HELLO" {
        let _ = ws.send(Message::Text("ERR expected: HELLO <code> <phone|pc>".into()));
        return Ok(());
    }
    let code = parts[1].to_string();
    let Some(role) = Role::parse(parts[2]) else {
        let _ = ws.send(Message::Text("ERR bad role".into()));
        return Ok(());
    };

    let partner: Option<Ws> = {
        let mut map = waiting.lock().unwrap();
        match map.remove(&code) {
            Some((prole, pws)) if prole == role.opposite() => Some(pws),
            Some(existing) => {
                map.insert(code.clone(), existing);
                let _ = ws.send(Message::Text("ERR code busy with same role".into()));
                return Ok(());
            }
            None => {
                map.insert(code.clone(), (role, ws));
                return Ok(()); // parked; partner's thread pipes
            }
        }
    };

    if let Some(mut partner_ws) = partner {
        let _ = ws.send(Message::Text("PAIRED".into()));
        let _ = partner_ws.send(Message::Text("PAIRED".into()));
        pipe_messages(ws, partner_ws);
    }
    Ok(())
}

/// Forward messages both ways. Single thread, short read timeouts:
/// WebSocket objects aren't splittable without async, and a 2 ms poll
/// adds negligible latency next to a WAN relay hop.
fn pipe_messages(mut a: Ws, mut b: Ws) {
    for s in [a.get_mut(), b.get_mut()] {
        let _ = s.set_read_timeout(Some(Duration::from_millis(2)));
    }
    loop {
        if !forward(&mut a, &mut b) || !forward(&mut b, &mut a) {
            return;
        }
    }
}

/// One non-blocking step: read one message from `from` (if any) and
/// forward it to `to`. Returns false when the pipe should close.
fn forward(from: &mut Ws, to: &mut Ws) -> bool {
    match from.read() {
        Ok(Message::Binary(data)) => to.send(Message::Binary(data)).is_ok(),
        Ok(Message::Text(t)) => to.send(Message::Text(t)).is_ok(),
        Ok(Message::Ping(p)) => {
            let _ = from.send(Message::Pong(p));
            true
        }
        Ok(Message::Close(_)) => false,
        Ok(_) => true,
        Err(tungstenite::Error::Io(e))
            if e.kind() == ErrorKind::WouldBlock || e.kind() == ErrorKind::TimedOut =>
        {
            true // nothing ready; keep polling
        }
        Err(_) => false,
    }
}
