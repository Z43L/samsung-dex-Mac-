//! Relay transport (Phase 5b) — the campus-network path.
//!
//! `RelayConnector` establishes a session through a DeXMonitor relay
//! (see `linux/RELAY-DESIGN.md`): two WebSocket connections (video +
//! control) paired by the 6-digit code the phone shows. Supports:
//!   - `wss://` with rustls + webpki roots (when the relay sits
//!     behind a Cloudflare Tunnel / Tailscale Funnel hostname);
//!   - `ws://` for local/plain relays;
//!   - HTTPS proxies via `HTTPS_PROXY`/`https_proxy` (HTTP CONNECT),
//!     because capped campus networks usually force one.
//!
//! The session state machine above this layer doesn't know the
//! difference: same handshake wait, same keyframe request, same
//! reconnect behaviour (with a fresh pairing on every attempt).

use crate::{Connector, Link, Result, SessionError};
use core_protocol::*;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tungstenite::Message;

type BoxStream = Box<dyn ReadWrite + Send>;
pub trait ReadWrite: Read + Write {}
impl<T: Read + Write> ReadWrite for T {}

pub type Ws = tungstenite::WebSocket<BoxStream>;

fn err(msg: impl Into<String>) -> SessionError {
    SessionError::Other(msg.into())
}

/// Parse `ws(s)://host[:port][/path]` into (secure, host, port, url).
fn parse_url(url: &str) -> Result<(bool, String, u16, String)> {
    let (secure, rest) = if let Some(r) = url.strip_prefix("wss://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("ws://") {
        (false, r)
    } else {
        return Err(err("la URL del relay debe empezar por ws:// o wss://"));
    };
    let hostport = rest.split('/').next().unwrap_or("");
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.parse::<u16>().map_err(|_| err("puerto inválido"))?),
        None => (hostport.to_string(), if secure { 443 } else { 80 }),
    };
    Ok((secure, host, port, url.to_string()))
}

fn proxy_from_env() -> Option<String> {
    std::env::var("HTTPS_PROXY")
        .ok()
        .filter(|v| !v.is_empty())
        .or_else(|| std::env::var("https_proxy").ok().filter(|v| !v.is_empty()))
}

/// Respect NO_PROXY (and loopback always): campus relays are public
/// and go through the proxy; a relay on localhost never does.
fn proxy_bypassed(host: &str) -> bool {
    if host == "localhost" || host == "127.0.0.1" || host == "::1" {
        return true;
    }
    let no_proxy = std::env::var("NO_PROXY")
        .ok()
        .or_else(|| std::env::var("no_proxy").ok())
        .unwrap_or_default();
    no_proxy
        .split(',')
        .map(|e| e.trim().trim_start_matches('.'))
        .any(|e| !e.is_empty() && (host == e || host.ends_with(&format!(".{e}"))))
}

/// Open the raw TCP stream to the target, going through the proxy
/// (HTTP CONNECT) when one is configured.
fn tcp_to(host: &str, port: u16) -> Result<TcpStream> {
    if let Some(proxy) = proxy_from_env().filter(|_| !proxy_bypassed(host)) {
        let purl = proxy.strip_prefix("http://").unwrap_or(&proxy);
        let (phost, pport) = match purl.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), p.parse::<u16>().unwrap_or(8080)),
            None => (purl.to_string(), 8080),
        };
        let mut stream = TcpStream::connect((phost.as_str(), pport))?;
        let req = format!("CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\n\r\n");
        stream.write_all(req.as_bytes())?;
        // Read until end of headers; expect a 200 status line.
        let mut buf = Vec::with_capacity(512);
        let mut byte = [0u8; 1];
        while !buf.ends_with(b"\r\n\r\n") && buf.len() < 8192 {
            if stream.read(&mut byte)? == 0 {
                break;
            }
            buf.push(byte[0]);
        }
        let head = String::from_utf8_lossy(&buf).to_string();
        if !head.contains(" 200") {
            return Err(err(format!("el proxy rechazó CONNECT: {}", head.lines().next().unwrap_or("?"))));
        }
        Ok(stream)
    } else {
        Ok(TcpStream::connect((host, port))?)
    }
}

/// Connect one WebSocket to the relay and register with HELLO.
pub fn ws_connect(base_url: &str, code: &str, role: &str) -> Result<Ws> {
    let (secure, host, port, _url) = parse_url(base_url)?;
    let mut tcp = tcp_to(&host, port)?;
    // Short read timeout from the start: Link::poll must not block.
    // (Socket option: survives the TLS/Box wrapping below.)
    tcp.set_read_timeout(Some(Duration::from_millis(2)))?;
    tcp.set_nodelay(true)?;

    let stream: BoxStream = if secure {
        let roots = rustls::RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.iter().cloned().collect(),
        };
        let config = rustls::ClientConfig::builder()
            .with_root_certificates(roots)
            .with_no_client_auth();
        let server_name = rustls::pki_types::ServerName::try_from(host.clone())
            .map_err(|_| err("nombre de servidor TLS inválido"))?;
        let conn = rustls::ClientConnection::new(Arc::new(config), server_name)
            .map_err(|e| err(format!("TLS: {e}")))?;
        Box::new(rustls::StreamOwned::new(conn, tcp))
    } else {
        Box::new(tcp)
    };

    let (mut ws, _resp) = tungstenite::client(base_url, stream)
        .map_err(|e| err(format!("handshake WebSocket: {e}")))?;
    ws.send(Message::Text(format!("HELLO {code} {role}").into()))
        .map_err(|e| err(format!("HELLO al relay: {e}")))?;
    // Wait for PAIRED (the relay pairs us with the phone side).
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match ws.read() {
            Ok(Message::Text(t)) if t == "PAIRED" => return Ok(ws),
            Ok(Message::Text(t)) => return Err(err(format!("relay: {t}"))),
            Ok(Message::Ping(p)) => {
                let _ = ws.send(Message::Pong(p));
            }
            Ok(_) => {}
            Err(tungstenite::Error::Io(e))
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut =>
            {
                if Instant::now() > deadline {
                    return Err(err("timeout esperando al teléfono en el relay (¿código correcto?)"));
                }
            }
            Err(e) => return Err(err(format!("relay: {e}"))),
        }
    }
}

/// A session link over the two relay WebSockets. Message-based twin
/// of `TcpLink`: binary messages feed the same frame decoders.
pub struct WsLink {
    video: Ws,
    control: Ws,
    video_decoder: FrameDecoder,
    control_decoder: FrameDecoder,
}

impl WsLink {
    fn drain(ws: &mut Ws, decoder: &mut FrameDecoder, out: &mut Vec<Frame>) -> Result<bool> {
        // Returns Ok(false) when the socket is closed for good.
        loop {
            match ws.read() {
                Ok(Message::Binary(data)) => out.extend(decoder.feed(&data)?),
                Ok(Message::Ping(p)) => {
                    let _ = ws.send(Message::Pong(p));
                }
                Ok(Message::Close(_)) => return Ok(false),
                Ok(_) => {}
                Err(tungstenite::Error::Io(e))
                    if e.kind() == std::io::ErrorKind::WouldBlock
                        || e.kind() == std::io::ErrorKind::TimedOut =>
                {
                    return Ok(true);
                }
                Err(_) => return Ok(false),
            }
        }
    }

    fn send_frame(ws: &mut Ws, channel: u8, flags: u8, payload: &[u8]) -> Result<()> {
        let frame = Frame::new(channel, flags, crate::now_us(), payload.to_vec());
        ws.send(Message::Binary(frame.encode().into()))
            .map_err(|e| SessionError::Other(format!("ws send: {e}")))
    }
}

impl Link for WsLink {
    fn poll(&mut self) -> Result<Vec<Frame>> {
        let mut out = Vec::new();
        if !Self::drain(&mut self.control, &mut self.control_decoder, &mut out)? {
            return Err(err("relay: canal de control cerrado"));
        }
        if !Self::drain(&mut self.video, &mut self.video_decoder, &mut out)? {
            return Err(err("relay: canal de vídeo cerrado"));
        }
        Ok(out)
    }

    fn send_control(&mut self, payload: &[u8]) -> Result<()> {
        Self::send_frame(&mut self.control, CH_CONTROL, FLAG_URGENT, payload)
    }

    fn send_input(&mut self, payload: &[u8]) -> Result<()> {
        Self::send_frame(&mut self.control, CH_INPUT, 0, payload)
    }

    fn close(&mut self) {
        let _ = self.video.close(None);
        let _ = self.control.close(None);
    }
}

/// Connector for the relay path: pair by code, then the same
/// handshake + keyframe ritual as the Wi-Fi connector.
pub struct RelayConnector {
    /// e.g. `wss://dex-relay.example.com` or `ws://127.0.0.1:4430`
    pub base_url: String,
    /// 6-digit base code shown by the phone.
    pub code: String,
}

impl Connector for RelayConnector {
    fn establish(&mut self, _profile: &DisplayProfile) -> Result<(Box<dyn Link>, Handshake)> {
        let video = ws_connect(&self.base_url, &format!("{}v", self.code), "pc")?;
        let control = ws_connect(&self.base_url, &format!("{}c", self.code), "pc")?;
        let mut link = WsLink {
            video,
            control,
            video_decoder: FrameDecoder::new(),
            control_decoder: FrameDecoder::new(),
        };
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            for frame in link.poll()? {
                if frame.channel == CH_CONTROL {
                    if let Ok(hs) = Handshake::decode(&frame.payload) {
                        link.send_control(&encode_command(CMD_REQUEST_KEYFRAME))?;
                        return Ok((Box::new(link), hs));
                    }
                }
            }
            if Instant::now() > deadline {
                link.close();
                return Err(SessionError::HandshakeTimeout);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}
