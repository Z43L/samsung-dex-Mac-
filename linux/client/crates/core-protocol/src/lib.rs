//! DeXMonitor binary protocol v1 — Rust port of Swift `CoreProtocol`
//! (Packet.swift + Messages.swift + DisplayProfile.swift), cross-checked
//! against `android-server/.../Protocol.java` and the live-validated
//! Python bench (`linux/phase0/dexbench/protocol.py`).
//!
//! Wire format: 16-byte big-endian header
//! `magic u16 | channel u8 | flags u8 | timestamp_us i64 | payload_len u32`
//! followed by the payload. Spec: `docs/protocol.md`.

use std::fmt;

pub const MAGIC: u16 = 0x4458; // "DX"
pub const HEADER_SIZE: usize = 16;
pub const VERSION: u8 = 1;
pub const MAX_PAYLOAD: usize = 16 * 1024 * 1024;

pub const CH_VIDEO: u8 = 0x01;
pub const CH_AUDIO: u8 = 0x02;
pub const CH_INPUT: u8 = 0x03;
pub const CH_CONTROL: u8 = 0x04;

pub const FLAG_CONFIG: u8 = 1 << 0;
pub const FLAG_KEYFRAME: u8 = 1 << 1;
pub const FLAG_HEVC: u8 = 1 << 2;
pub const FLAG_URGENT: u8 = 1 << 3;

pub const CODEC_H264: u8 = 0x01;
pub const CODEC_HEVC: u8 = 0x02;

pub const CTRL_HANDSHAKE: u8 = 0x01;
pub const CTRL_TELEMETRY: u8 = 0x02;
pub const CTRL_CLIPBOARD: u8 = 0x03;
pub const CTRL_COMMAND: u8 = 0x04;

pub const CMD_REQUEST_KEYFRAME: u8 = 0x01;
pub const CMD_SCREEN_OFF: u8 = 0x02;
pub const CMD_SCREEN_ON: u8 = 0x03;
pub const CMD_NAV_BACK: u8 = 0x04;
pub const CMD_NAV_HOME: u8 = 0x05;
pub const CMD_NAV_RECENTS: u8 = 0x06;
pub const CMD_PING: u8 = 0x07;
pub const CMD_PONG: u8 = 0x08;

pub const INPUT_MOUSE: u8 = 0x01;
pub const INPUT_KEYBOARD: u8 = 0x02;

#[derive(Debug, Clone, PartialEq)]
pub enum ProtocolError {
    InvalidMagic(u16),
    UnknownChannel(u8),
    PayloadTooLarge(usize),
    NotHandshake,
    NotTelemetry,
    NotClipboard,
    NotCommand,
    NotInput,
    Truncated,
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProtocolError::InvalidMagic(m) => write!(f, "invalid magic 0x{m:04x}"),
            ProtocolError::UnknownChannel(c) => write!(f, "unknown channel 0x{c:02x}"),
            ProtocolError::PayloadTooLarge(n) => write!(f, "payload too large: {n}"),
            ProtocolError::NotHandshake => write!(f, "not a handshake payload"),
            ProtocolError::NotTelemetry => write!(f, "not a telemetry payload"),
            ProtocolError::NotClipboard => write!(f, "not a clipboard payload"),
            ProtocolError::NotCommand => write!(f, "not a command payload"),
            ProtocolError::NotInput => write!(f, "not an input payload"),
            ProtocolError::Truncated => write!(f, "payload truncated"),
        }
    }
}

impl std::error::Error for ProtocolError {}

pub type Result<T> = std::result::Result<T, ProtocolError>;

#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub channel: u8,
    pub flags: u8,
    pub timestamp_us: i64,
    pub payload: Vec<u8>,
}

impl Frame {
    pub fn new(channel: u8, flags: u8, timestamp_us: i64, payload: Vec<u8>) -> Self {
        Self { channel, flags, timestamp_us, payload }
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(HEADER_SIZE + self.payload.len());
        out.extend_from_slice(&MAGIC.to_be_bytes());
        out.push(self.channel);
        out.push(self.flags);
        out.extend_from_slice(&self.timestamp_us.to_be_bytes());
        out.extend_from_slice(&(self.payload.len() as u32).to_be_bytes());
        out.extend_from_slice(&self.payload);
        out
    }
}

fn is_known_channel(c: u8) -> bool {
    matches!(c, CH_VIDEO | CH_AUDIO | CH_INPUT | CH_CONTROL)
}

/// Incremental TCP stream decoder (port of Swift `FrameDecoder`).
/// On a protocol violation the internal buffer is cleared and an error
/// is returned, mirroring the Swift/Python behavior.
#[derive(Default)]
pub struct FrameDecoder {
    buf: Vec<u8>,
}

impl FrameDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.buf.clear();
    }

    pub fn feed(&mut self, chunk: &[u8]) -> Result<Vec<Frame>> {
        if chunk.is_empty() {
            return Ok(Vec::new());
        }
        self.buf.extend_from_slice(chunk);
        let mut frames = Vec::new();
        while self.buf.len() >= HEADER_SIZE {
            let magic = u16::from_be_bytes([self.buf[0], self.buf[1]]);
            if magic != MAGIC {
                self.buf.clear();
                return Err(ProtocolError::InvalidMagic(magic));
            }
            let channel = self.buf[2];
            if !is_known_channel(channel) {
                self.buf.clear();
                return Err(ProtocolError::UnknownChannel(channel));
            }
            let plen = u32::from_be_bytes([self.buf[12], self.buf[13], self.buf[14], self.buf[15]]) as usize;
            if plen > MAX_PAYLOAD {
                self.buf.clear();
                return Err(ProtocolError::PayloadTooLarge(plen));
            }
            let total = HEADER_SIZE + plen;
            if self.buf.len() < total {
                break;
            }
            let flags = self.buf[3];
            let timestamp_us = i64::from_be_bytes(self.buf[4..12].try_into().unwrap());
            let payload = self.buf[HEADER_SIZE..total].to_vec();
            frames.push(Frame { channel, flags, timestamp_us, payload });
            self.buf.drain(..total);
        }
        Ok(frames)
    }
}

// ---- Control payloads ----

#[derive(Debug, Clone, PartialEq)]
pub struct Handshake {
    pub version: u8,
    pub codec: u8,
    pub display_id: i32,
    pub width: u16,
    pub height: u16,
    pub dpi: u16,
    pub device_name: String,
}

impl Handshake {
    pub fn codec_name(&self) -> &'static str {
        if self.codec == CODEC_HEVC { "HEVC" } else { "H.264" }
    }

    pub fn decode(payload: &[u8]) -> Result<Self> {
        if payload.len() < 15 || payload[0] != CTRL_HANDSHAKE {
            return Err(ProtocolError::NotHandshake);
        }
        let display_id = i32::from_be_bytes(payload[3..7].try_into().unwrap());
        let width = u16::from_be_bytes(payload[7..9].try_into().unwrap());
        let height = u16::from_be_bytes(payload[9..11].try_into().unwrap());
        let dpi = u16::from_be_bytes(payload[11..13].try_into().unwrap());
        let name_len = u16::from_be_bytes(payload[13..15].try_into().unwrap()) as usize;
        if payload.len() < 15 + name_len {
            return Err(ProtocolError::Truncated);
        }
        let device_name = String::from_utf8_lossy(&payload[15..15 + name_len]).into_owned();
        Ok(Handshake {
            version: payload[1],
            codec: payload[2],
            display_id,
            width,
            height,
            dpi,
            device_name,
        })
    }

    pub fn encode_payload(&self) -> Vec<u8> {
        let nb = self.device_name.as_bytes();
        let nb = &nb[..nb.len().min(65535)];
        let mut out = Vec::with_capacity(15 + nb.len());
        out.push(CTRL_HANDSHAKE);
        out.push(self.version);
        out.push(self.codec);
        out.extend_from_slice(&self.display_id.to_be_bytes());
        out.extend_from_slice(&self.width.to_be_bytes());
        out.extend_from_slice(&self.height.to_be_bytes());
        out.extend_from_slice(&self.dpi.to_be_bytes());
        out.extend_from_slice(&(nb.len() as u16).to_be_bytes());
        out.extend_from_slice(nb);
        out
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Telemetry {
    pub battery: u8,
    pub charging: bool,
    pub fps: f32,
    pub bitrate_kbps: u32,
}

impl Telemetry {
    pub fn decode(payload: &[u8]) -> Result<Self> {
        if payload.len() < 9 || payload[0] != CTRL_TELEMETRY {
            return Err(ProtocolError::NotTelemetry);
        }
        let fps_tenths = u16::from_be_bytes(payload[3..5].try_into().unwrap());
        let bitrate = u32::from_be_bytes(payload[5..9].try_into().unwrap());
        Ok(Telemetry {
            battery: payload[1],
            charging: payload[2] != 0,
            fps: fps_tenths as f32 / 10.0,
            bitrate_kbps: bitrate,
        })
    }

    pub fn encode_payload(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(9);
        out.push(CTRL_TELEMETRY);
        out.push(self.battery.min(100));
        out.push(if self.charging { 1 } else { 0 });
        let fps_tenths = (self.fps.clamp(0.0, 6553.5) * 10.0).round() as u16;
        out.extend_from_slice(&fps_tenths.to_be_bytes());
        out.extend_from_slice(&self.bitrate_kbps.to_be_bytes());
        out
    }
}

pub fn encode_command(command: u8) -> Vec<u8> {
    vec![CTRL_COMMAND, command]
}

pub fn decode_command(payload: &[u8]) -> Result<u8> {
    if payload.len() < 2 || payload[0] != CTRL_COMMAND {
        return Err(ProtocolError::NotCommand);
    }
    Ok(payload[1])
}

pub fn encode_clipboard(text: &str) -> Vec<u8> {
    let utf8 = text.as_bytes();
    let mut out = Vec::with_capacity(5 + utf8.len());
    out.push(CTRL_CLIPBOARD);
    out.extend_from_slice(&(utf8.len() as u32).to_be_bytes());
    out.extend_from_slice(utf8);
    out
}

pub fn decode_clipboard(payload: &[u8]) -> Result<String> {
    if payload.len() < 5 || payload[0] != CTRL_CLIPBOARD {
        return Err(ProtocolError::NotClipboard);
    }
    let n = u32::from_be_bytes(payload[1..5].try_into().unwrap()) as usize;
    if payload.len() < 5 + n {
        return Err(ProtocolError::Truncated);
    }
    Ok(String::from_utf8_lossy(&payload[5..5 + n]).into_owned())
}

// ---- Input payloads ----

#[derive(Debug, Clone, PartialEq)]
pub struct MouseEvent {
    pub action: u8,
    pub buttons: u32,
    pub x: f32,
    pub y: f32,
    pub scroll_x: f32,
    pub scroll_y: f32,
}

impl MouseEvent {
    pub fn encode_payload(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(22);
        out.push(INPUT_MOUSE);
        out.push(self.action);
        out.extend_from_slice(&self.buttons.to_be_bytes());
        out.extend_from_slice(&self.x.to_be_bytes());
        out.extend_from_slice(&self.y.to_be_bytes());
        out.extend_from_slice(&self.scroll_x.to_be_bytes());
        out.extend_from_slice(&self.scroll_y.to_be_bytes());
        out
    }

    pub fn decode(payload: &[u8]) -> Result<Self> {
        if payload.len() < 22 || payload[0] != INPUT_MOUSE {
            return Err(ProtocolError::NotInput);
        }
        Ok(MouseEvent {
            action: payload[1],
            buttons: u32::from_be_bytes(payload[2..6].try_into().unwrap()),
            x: f32::from_be_bytes(payload[6..10].try_into().unwrap()),
            y: f32::from_be_bytes(payload[10..14].try_into().unwrap()),
            scroll_x: f32::from_be_bytes(payload[14..18].try_into().unwrap()),
            scroll_y: f32::from_be_bytes(payload[18..22].try_into().unwrap()),
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct KeyboardEvent {
    pub action: u8,
    pub android_keycode: i32,
    pub meta_state: i32,
    pub repeat: u16,
}

impl KeyboardEvent {
    pub fn encode_payload(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(12);
        out.push(INPUT_KEYBOARD);
        out.push(self.action);
        out.extend_from_slice(&self.android_keycode.to_be_bytes());
        out.extend_from_slice(&self.meta_state.to_be_bytes());
        out.extend_from_slice(&self.repeat.to_be_bytes());
        out
    }

    pub fn decode(payload: &[u8]) -> Result<Self> {
        if payload.len() < 12 || payload[0] != INPUT_KEYBOARD {
            return Err(ProtocolError::NotInput);
        }
        Ok(KeyboardEvent {
            action: payload[1],
            android_keycode: i32::from_be_bytes(payload[2..6].try_into().unwrap()),
            meta_state: i32::from_be_bytes(payload[6..10].try_into().unwrap()),
            repeat: u16::from_be_bytes(payload[10..12].try_into().unwrap()),
        })
    }
}

// ---- Display profiles (port of Swift DisplayProfile.presets) ----

#[derive(Debug, Clone, PartialEq)]
pub struct DisplayProfile {
    pub id: &'static str,
    pub name: &'static str,
    pub width: u32,
    pub height: u32,
    pub dpi: u32,
    pub fps: u32,
    pub bitrate_mbps: u32,
    pub codec: u8,
    pub enable_audio: bool,
    pub turn_off_phone_screen: bool,
}

impl DisplayProfile {
    pub fn aspect(&self) -> f64 {
        self.width as f64 / (self.height.max(1) as f64)
    }
}

/// Faithful port of Swift `DisplayProfile.presets`.
pub const PRESETS: &[DisplayProfile] = &[
    DisplayProfile { id: "fhd-60", name: "Full HD (1920×1080 · 60Hz)", width: 1920, height: 1080, dpi: 160, fps: 60, bitrate_mbps: 14, codec: CODEC_HEVC, enable_audio: true, turn_off_phone_screen: true },
    DisplayProfile { id: "qhd-60", name: "QHD 2K (2560×1440 · 60Hz)", width: 2560, height: 1440, dpi: 213, fps: 60, bitrate_mbps: 22, codec: CODEC_HEVC, enable_audio: true, turn_off_phone_screen: true },
    DisplayProfile { id: "macbook-16-10", name: "MacBook Pro 16:10 (2560×1600 · 60Hz)", width: 2560, height: 1600, dpi: 220, fps: 60, bitrate_mbps: 24, codec: CODEC_HEVC, enable_audio: true, turn_off_phone_screen: true },
    DisplayProfile { id: "ultrawide-21-9", name: "Ultrawide (3440×1440 · 60Hz)", width: 3440, height: 1440, dpi: 213, fps: 60, bitrate_mbps: 28, codec: CODEC_HEVC, enable_audio: true, turn_off_phone_screen: true },
    DisplayProfile { id: "uhd-4k", name: "4K UHD (3840×2160 · 60Hz)", width: 3840, height: 2160, dpi: 320, fps: 60, bitrate_mbps: 34, codec: CODEC_HEVC, enable_audio: true, turn_off_phone_screen: true },
];

/// Linux default: Full HD (the design doc replaces the Mac 16:10 default
/// with detection of the real monitor; FHD is the safe floor).
pub const DEFAULT_PRESET: &DisplayProfile = &PRESETS[0];
