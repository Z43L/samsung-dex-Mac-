//! dexmonitor-relay — the pairing server (Phase 5a: plain TCP).
//! Usage: dexmonitor-relay [listen_addr]   (default 0.0.0.0:4430)
//! Phase 5b wraps this core in WSS/443 with HTTPS-proxy support.

use std::net::TcpListener;

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let ws_mode = args.iter().any(|a| a == "--ws");
    let addr = args.iter().find(|a| a.contains(':') && !a.starts_with('-'))
        .cloned().unwrap_or_else(|| "0.0.0.0:4430".to_string());
    let listener = TcpListener::bind(&addr)?;
    if ws_mode {
        eprintln!("dexmonitor-relay (WebSocket) escuchando en {addr}");
        relay::ws::serve_ws(listener);
    } else {
        eprintln!("dexmonitor-relay (TCP) escuchando en {addr}");
        relay::serve(listener);
    }
    Ok(())
}
