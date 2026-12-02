//! Wi-Fi-first session controller — the piece the macOS app does NOT
//! have. Port of the Swift `SessionController` responsibilities plus
//! the Phase-3 additions from `linux/PORT-DESIGN.md` §4:
//!
//! - Automatic reconnection: `Connected → Degraded → Reconnecting`
//!   with backoff 1/2/4/8/15 s; re-discovery (the Wireless ADB port
//!   changes), re-connect, re-deploy, re-handshake, IDR keyframe
//!   request. The window never closes by itself.
//! - Adaptive bitrate: sustained RTT > 80 ms steps the profile down;
//!   a stable good streak steps it back up (profile changes apply on
//!   the next (re)connect — the server takes its profile at launch).
//! - Ping/pong every 2 s drives RTT, exactly like the Swift app.
//!
//! Everything is driven by `tick(now)` with an injected clock and a
//! `Connector` trait, so the whole machine is testable headless.

pub mod relay;

use core_protocol::*;
use std::collections::VecDeque;
use std::fmt;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

pub const PING_INTERVAL: Duration = Duration::from_secs(2);
pub const PONG_TIMEOUT: Duration = Duration::from_secs(5);
pub const RTT_DEGRADED_MS: f64 = 80.0;
pub const RTT_RECOVERED_MS: f64 = 50.0;
pub const BACKOFF: &[Duration] = &[
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
    Duration::from_secs(8),
    Duration::from_secs(15),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Disconnected,
    Connecting,
    Connected,
    Degraded,
    Reconnecting,
}

#[derive(Debug)]
pub enum SessionError {
    Io(std::io::Error),
    Protocol(ProtocolError),
    Adb(core_adb::AdbError),
    HandshakeTimeout,
    Other(String),
}

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SessionError::Io(e) => write!(f, "{e}"),
            SessionError::Protocol(e) => write!(f, "{e}"),
            SessionError::Adb(e) => write!(f, "{e}"),
            SessionError::HandshakeTimeout => write!(f, "handshake timeout"),
            SessionError::Other(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for SessionError {}

impl From<std::io::Error> for SessionError {
    fn from(e: std::io::Error) -> Self {
        SessionError::Io(e)
    }
}

impl From<ProtocolError> for SessionError {
    fn from(e: ProtocolError) -> Self {
        SessionError::Protocol(e)
    }
}

impl From<core_adb::AdbError> for SessionError {
    fn from(e: core_adb::AdbError) -> Self {
        SessionError::Adb(e)
    }
}

pub type Result<T> = std::result::Result<T, SessionError>;

/// A live pair of protocol streams (video + control) with the server.
/// Implementations must be non-blocking: `poll` returns immediately
/// with whatever frames are available.
pub trait Link {
    fn poll(&mut self) -> Result<Vec<Frame>>;
    fn send_control(&mut self, payload: &[u8]) -> Result<()>;
    fn send_input(&mut self, payload: &[u8]) -> Result<()>;
    fn close(&mut self);
}

/// Establishes a new link. Each call performs the full chain for its
/// medium; for Wi-Fi: mDNS re-discovery → adb connect → deploy server
/// → TCP connect → handshake (see `WifiConnector`).
pub trait Connector {
    fn establish(&mut self, profile: &DisplayProfile) -> Result<(Box<dyn Link>, Handshake)>;
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    StateChanged(State),
    Handshake(Handshake),
    VideoFrame(Frame),
    AudioFrame(Frame),
    Telemetry(Telemetry),
    Rtt(f64),
    ProfileChanged(usize),
    ReconnectScheduled { attempt: u32, delay: Duration },
}

/// TCP link over the adb-forwarded loopback ports (the production
/// transport: everything rides Wireless ADB TLS underneath).
pub struct TcpLink {
    video: TcpStream,
    control: TcpStream,
    video_decoder: FrameDecoder,
    control_decoder: FrameDecoder,
}

impl TcpLink {
    pub fn connect_local() -> Result<Self> {
        let video = TcpStream::connect(("127.0.0.1", core_adb::VIDEO_PORT))?;
        let control = TcpStream::connect(("127.0.0.1", core_adb::CONTROL_PORT))?;
        for s in [&video, &control] {
            s.set_nonblocking(true)?;
            s.set_nodelay(true)?;
        }
        Ok(TcpLink {
            video,
            control,
            video_decoder: FrameDecoder::new(),
            control_decoder: FrameDecoder::new(),
        })
    }

    fn drain(stream: &mut TcpStream, decoder: &mut FrameDecoder, out: &mut Vec<Frame>) -> Result<()> {
        let mut buf = [0u8; 65536];
        loop {
            match stream.read(&mut buf) {
                Ok(0) => {
                    return Err(SessionError::Other("stream closed by server".into()));
                }
                Ok(n) => out.extend(decoder.feed(&buf[..n])?),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return Ok(()),
                Err(e) => return Err(SessionError::Io(e)),
            }
        }
    }
}

impl Link for TcpLink {
    fn poll(&mut self) -> Result<Vec<Frame>> {
        let mut out = Vec::new();
        Self::drain(&mut self.control, &mut self.control_decoder, &mut out)?;
        Self::drain(&mut self.video, &mut self.video_decoder, &mut out)?;
        Ok(out)
    }

    fn send_control(&mut self, payload: &[u8]) -> Result<()> {
        let frame = Frame::new(CH_CONTROL, FLAG_URGENT, now_us(), payload.to_vec());
        self.control.write_all(&frame.encode())?;
        Ok(())
    }

    fn send_input(&mut self, payload: &[u8]) -> Result<()> {
        let frame = Frame::new(CH_INPUT, 0, now_us(), payload.to_vec());
        self.control.write_all(&frame.encode())?;
        Ok(())
    }

    fn close(&mut self) {
        use std::net::Shutdown;
        let _ = self.video.shutdown(Shutdown::Both);
        let _ = self.control.shutdown(Shutdown::Both);
    }
}

pub(crate) fn now_us() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_micros() as i64)
        .unwrap_or(0)
}

/// Production Wi-Fi connector: discovery → adb → deploy → TCP →
/// handshake, exactly the chain proven in Phase 0.
pub struct WifiConnector {
    pub adb: core_adb::Adb,
    pub discover_attempts: usize,
    pub discover_timeout: Duration,
}

impl Connector for WifiConnector {
    fn establish(&mut self, profile: &DisplayProfile) -> Result<(Box<dyn Link>, Handshake)> {
        // 1. Re-discover: the Wireless ADB port changes between
        //    activations, so the endpoint is never cached. Android's
        //    responder is intermittent — retry whole discoveries.
        let mut endpoint = None;
        for _ in 0..self.discover_attempts {
            let found = core_discovery::discover(
                self.discover_timeout,
                &[core_discovery::SERVICE_CONNECT],
            )
            .map_err(|e| SessionError::Other(e.to_string()))?;
            if let Some(ep) = found.into_iter().find(|e| e.address().is_some()) {
                endpoint = Some(ep);
                break;
            }
        }
        let ep = endpoint.ok_or_else(|| {
            SessionError::Other("teléfono no encontrado por mDNS (¿Depuración inalámbrica activa?)".into())
        })?;
        let host = ep.addresses.first().cloned().unwrap_or_default();
        let port = ep.port.unwrap_or(0);
        // 2. adb connect (already-paired devices need no new pairing).
        self.adb.connect(&host, port)?;
        let serial = format!("{host}:{port}");
        // 3. Deploy + launch the server with the requested profile.
        let cfg = core_adb::LaunchConfig {
            width: profile.width,
            height: profile.height,
            dpi: profile.dpi,
            fps: profile.fps,
            bitrate_mbps: profile.bitrate_mbps,
            codec: if profile.codec == CODEC_HEVC { "hevc" } else { "h264" },
            audio: profile.enable_audio,
            screen_off: profile.turn_off_phone_screen,
        };
        let _server_child = self.adb.deploy_and_launch(&serial, &cfg, Duration::from_secs(10))?;
        // The adb shell child hosts the server. `Child` does not kill
        // on drop; the server exits by itself when the control stream
        // hits EOF (session close), which also ends the shell child.
        // 4. TCP connect + handshake (first control frame).
        let mut link = TcpLink::connect_local()?;
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            for frame in link.poll()? {
                if frame.channel == CH_CONTROL {
                    if let Ok(hs) = Handshake::decode(&frame.payload) {
                        // Ask for a fresh IDR so the picture starts clean.
                        link.send_control(&encode_command(CMD_REQUEST_KEYFRAME))?;
                        return Ok((Box::new(link), hs));
                    }
                }
            }
            if Instant::now() > deadline {
                link.close();
                return Err(SessionError::HandshakeTimeout);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

pub struct Session<C: Connector> {
    connector: C,
    state: State,
    link: Option<Box<dyn Link>>,
    pub profile_idx: usize,
    pub base_profile_idx: usize,
    last_ping_at: Option<Instant>,
    ping_sent_at: Option<Instant>,
    last_pong_at: Option<Instant>,
    pub last_rtt_ms: Option<f64>,
    high_rtt_streak: u32,
    good_streak_since: Option<Instant>,
    reconnect_attempt: u32,
    next_attempt_at: Option<Instant>,
    events: VecDeque<Event>,
}

impl<C: Connector> Session<C> {
    pub fn new(connector: C, base_profile_idx: usize) -> Self {
        Session {
            connector,
            state: State::Disconnected,
            link: None,
            profile_idx: base_profile_idx,
            base_profile_idx,
            last_ping_at: None,
            ping_sent_at: None,
            last_pong_at: None,
            last_rtt_ms: None,
            high_rtt_streak: 0,
            good_streak_since: None,
            reconnect_attempt: 0,
            next_attempt_at: None,
            events: VecDeque::new(),
        }
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn drain_events(&mut self) -> Vec<Event> {
        self.events.drain(..).collect()
    }

    fn set_state(&mut self, s: State) {
        if self.state != s {
            self.state = s;
            self.events.push_back(Event::StateChanged(s));
        }
    }

    pub fn start(&mut self, now: Instant) {
        if self.state == State::Disconnected {
            self.reconnect_attempt = 0;
            self.try_connect(now);
        }
    }

    fn try_connect(&mut self, now: Instant) {
        self.set_state(State::Connecting);
        let profile = &PRESETS[self.profile_idx.min(PRESETS.len() - 1)];
        match self.connector.establish(profile) {
            Ok((link, hs)) => {
                self.link = Some(link);
                self.reconnect_attempt = 0;
                self.last_ping_at = Some(now);
                self.last_pong_at = Some(now);
                self.ping_sent_at = None;
                self.high_rtt_streak = 0;
                self.good_streak_since = None;
                self.events.push_back(Event::Handshake(hs));
                self.set_state(State::Connected);
            }
            Err(_) => {
                self.schedule_reconnect(now);
            }
        }
    }

    fn schedule_reconnect(&mut self, now: Instant) {
        if let Some(mut link) = self.link.take() {
            link.close();
        }
        self.reconnect_attempt += 1;
        let idx = ((self.reconnect_attempt - 1) as usize).min(BACKOFF.len() - 1);
        let delay = BACKOFF[idx];
        self.next_attempt_at = Some(now + delay);
        self.events.push_back(Event::ReconnectScheduled {
            attempt: self.reconnect_attempt,
            delay,
        });
        self.set_state(State::Reconnecting);
    }

    pub fn send_input(&mut self, payload: &[u8]) -> Result<()> {
        match &mut self.link {
            Some(link) => link.send_input(payload),
            None => Err(SessionError::Other("no active link".into())),
        }
    }

    pub fn send_control(&mut self, payload: &[u8]) -> Result<()> {
        match &mut self.link {
            Some(link) => link.send_control(payload),
            None => Err(SessionError::Other("no active link".into())),
        }
    }

    /// Drive the machine. Call regularly (UI timer / main loop).
    pub fn tick(&mut self, now: Instant) {
        match self.state {
            State::Reconnecting => {
                if let Some(at) = self.next_attempt_at {
                    if now >= at {
                        self.try_connect(now);
                    }
                }
            }
            State::Connected | State::Degraded => self.tick_connected(now),
            _ => {}
        }
    }

    fn tick_connected(&mut self, now: Instant) {
        // 1. Poll frames.
        let frames = match &mut self.link {
            Some(link) => link.poll(),
            None => return,
        };
        let frames = match frames {
            Ok(f) => f,
            Err(_) => {
                self.schedule_reconnect(now);
                return;
            }
        };
        for frame in frames {
            match frame.channel {
                CH_VIDEO => self.events.push_back(Event::VideoFrame(frame)),
                CH_AUDIO => self.events.push_back(Event::AudioFrame(frame)),
                CH_CONTROL => {
                    if frame.payload.first() == Some(&CTRL_TELEMETRY) {
                        if let Ok(t) = Telemetry::decode(&frame.payload) {
                            self.events.push_back(Event::Telemetry(t));
                        }
                    } else if frame.payload.first() == Some(&CTRL_COMMAND)
                        && frame.payload.get(1) == Some(&CMD_PONG)
                    {
                        self.last_pong_at = Some(now);
                        if let Some(sent) = self.ping_sent_at.take() {
                            let rtt = now.duration_since(sent).as_secs_f64() * 1000.0;
                            self.last_rtt_ms = Some(rtt);
                            self.events.push_back(Event::Rtt(rtt));
                            self.on_rtt(now, rtt);
                        }
                    }
                }
                _ => {}
            }
        }

        // 2. Pong timeout -> reconnect.
        if let Some(last_pong) = self.last_pong_at {
            if now.duration_since(last_pong) > PONG_TIMEOUT {
                self.schedule_reconnect(now);
                return;
            }
        }

        // 3. Ping cadence.
        let due = self
            .last_ping_at
            .map(|t| now.duration_since(t) >= PING_INTERVAL)
            .unwrap_or(true);
        if due {
            self.last_ping_at = Some(now);
            self.ping_sent_at = Some(now);
            let _ = self.send_control(&encode_command(CMD_PING));
        }

        // 4. Recovery: in Degraded with a stable good streak, step up.
        if self.state == State::Degraded {
            if let Some(since) = self.good_streak_since {
                if now.duration_since(since) >= Duration::from_secs(30) {
                    if self.profile_idx < self.base_profile_idx {
                        self.profile_idx += 1;
                        self.events.push_back(Event::ProfileChanged(self.profile_idx));
                    }
                    self.set_state(State::Connected);
                    self.good_streak_since = None;
                }
            }
        }
    }

    fn on_rtt(&mut self, now: Instant, rtt: f64) {
        if rtt > RTT_DEGRADED_MS {
            self.high_rtt_streak += 1;
            self.good_streak_since = None;
            if self.high_rtt_streak >= 3 && self.state == State::Connected {
                // Step the profile down one rung (applies on reconnect;
                // the HUD shows the pending profile immediately).
                if self.profile_idx > 0 {
                    self.profile_idx -= 1;
                    self.events.push_back(Event::ProfileChanged(self.profile_idx));
                }
                self.set_state(State::Degraded);
            }
        } else {
            self.high_rtt_streak = 0;
            if rtt < RTT_RECOVERED_MS && self.state == State::Degraded {
                if self.good_streak_since.is_none() {
                    self.good_streak_since = Some(now);
                }
            } else if self.state == State::Degraded {
                self.good_streak_since = None;
            }
        }
    }
}
