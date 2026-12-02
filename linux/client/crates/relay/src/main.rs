//! dexmonitor-relay — the pairing server (Phase 5a: plain TCP).
//! Usage: dexmonitor-relay [listen_addr]   (default 0.0.0.0:4430)
//! Phase 5b wraps this core in WSS/443 with HTTPS-proxy support.

use std::net::TcpListener;

fn main() -> std::io::Result<()> {
    let addr = std::env::args().nth(1).unwrap_or_else(|| "0.0.0.0:4430".to_string());
    let listener = TcpListener::bind(&addr)?;
    eprintln!("dexmonitor-relay escuchando en {addr}");
    relay::serve(listener);
    Ok(())
}
