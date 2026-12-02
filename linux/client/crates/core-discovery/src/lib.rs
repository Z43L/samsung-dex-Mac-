//! Minimal DNS-SD / mDNS client — implemented from scratch (port of the
//! live-validated Python bench `linux/phase0/dexbench/mdns.py`).
//!
//! Replaces macOS NWBrowser/Bonjour (CoreDiscovery) without Avahi or any
//! external daemon: sends PTR queries for the Android Wireless Debugging
//! services to 224.0.0.251:5353 and parses PTR/SRV/A/AAAA/TXT answers,
//! including DNS name compression. `libc` is used only for three
//! `setsockopt` calls the std library does not expose.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, UdpSocket};
use std::os::unix::io::AsRawFd;
use std::time::{Duration, Instant};

pub const MDNS_ADDR: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
pub const MDNS_PORT: u16 = 5353;

pub const SERVICE_CONNECT: &str = "_adb-tls-connect._tcp.local";
pub const SERVICE_PAIRING: &str = "_adb-tls-pairing._tcp.local";

pub const T_A: u16 = 1;
pub const T_PTR: u16 = 12;
pub const T_TXT: u16 = 16;
pub const T_AAAA: u16 = 28;
pub const T_SRV: u16 = 33;

#[derive(Debug)]
pub enum DiscoveryError {
    Io(io::Error),
    Malformed(&'static str),
}

impl fmt::Display for DiscoveryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DiscoveryError::Io(e) => write!(f, "{e}"),
            DiscoveryError::Malformed(m) => write!(f, "malformed DNS message: {m}"),
        }
    }
}

impl std::error::Error for DiscoveryError {}

impl From<io::Error> for DiscoveryError {
    fn from(e: io::Error) -> Self {
        DiscoveryError::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, DiscoveryError>;

pub fn encode_name(name: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for label in name.trim_end_matches('.').split('.') {
        let b = label.as_bytes();
        out.push(b.len() as u8);
        out.extend_from_slice(b);
    }
    out.push(0);
    out
}

/// Query header: id=0, flags=0, qd=1. Qclass 0x8001 = QU bit (unicast
/// response requested) | IN.
pub fn build_query(name: &str, qtype: u16) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&encode_name(name));
    out.extend_from_slice(&qtype.to_be_bytes());
    out.extend_from_slice(&0x8001u16.to_be_bytes());
    out
}

pub fn decode_name(msg: &[u8], mut offset: usize) -> Result<(String, usize)> {
    let mut labels: Vec<String> = Vec::new();
    let mut jumped = false;
    let mut next_offset = offset;
    let mut seen = 0u32;
    loop {
        if offset >= msg.len() {
            return Err(DiscoveryError::Malformed("name out of bounds"));
        }
        let length = msg[offset] as usize;
        if length == 0 {
            if !jumped {
                next_offset = offset + 1;
            }
            break;
        }
        if length & 0xC0 == 0xC0 {
            if offset + 1 >= msg.len() {
                return Err(DiscoveryError::Malformed("bad compression pointer"));
            }
            let pointer = ((length & 0x3F) << 8) | msg[offset + 1] as usize;
            if !jumped {
                next_offset = offset + 2;
            }
            offset = pointer;
            jumped = true;
            seen += 1;
            if seen > 20 {
                return Err(DiscoveryError::Malformed("compression loop"));
            }
            continue;
        }
        offset += 1;
        if offset + length > msg.len() {
            return Err(DiscoveryError::Malformed("label out of bounds"));
        }
        labels.push(String::from_utf8_lossy(&msg[offset..offset + length]).into_owned());
        offset += length;
    }
    Ok((labels.join("."), next_offset))
}

#[derive(Debug, Clone, PartialEq)]
pub enum RecordData {
    Ptr(String),
    Srv { host: String, port: u16 },
    A(Ipv4Addr),
    Aaaa(Ipv6Addr),
    Txt(HashMap<String, String>),
    Raw(Vec<u8>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    pub name: String,
    pub rtype: u16,
    pub ttl: u32,
    pub data: RecordData,
}

pub fn parse_message(msg: &[u8]) -> Vec<Record> {
    if msg.len() < 12 {
        return Vec::new();
    }
    let qd = u16::from_be_bytes([msg[4], msg[5]]) as usize;
    let total_rr = u16::from_be_bytes([msg[6], msg[7]]) as usize
        + u16::from_be_bytes([msg[8], msg[9]]) as usize
        + u16::from_be_bytes([msg[10], msg[11]]) as usize;
    let mut offset = 12usize;
    for _ in 0..qd {
        match decode_name(msg, offset) {
            Ok((_, next)) => offset = next + 4,
            Err(_) => return Vec::new(),
        }
    }
    let mut records = Vec::new();
    for _ in 0..total_rr {
        if offset >= msg.len() {
            break;
        }
        let (name, next) = match decode_name(msg, offset) {
            Ok(v) => v,
            Err(_) => break,
        };
        offset = next;
        if offset + 10 > msg.len() {
            break;
        }
        let rtype = u16::from_be_bytes([msg[offset], msg[offset + 1]]);
        let ttl = u32::from_be_bytes(msg[offset + 4..offset + 8].try_into().unwrap());
        let rdlen = u16::from_be_bytes([msg[offset + 8], msg[offset + 9]]) as usize;
        offset += 10;
        let rdata_off = offset;
        if offset + rdlen > msg.len() {
            break;
        }
        let rdata = &msg[offset..offset + rdlen];
        offset += rdlen;
        let data = match rtype {
            T_PTR => match decode_name(msg, rdata_off) {
                Ok((ptr, _)) => RecordData::Ptr(ptr),
                Err(_) => continue,
            },
            T_SRV if rdata.len() >= 6 => {
                let port = u16::from_be_bytes([rdata[4], rdata[5]]);
                match decode_name(msg, rdata_off + 6) {
                    Ok((host, _)) => RecordData::Srv { host, port },
                    Err(_) => continue,
                }
            }
            T_A if rdata.len() == 4 => RecordData::A(Ipv4Addr::new(rdata[0], rdata[1], rdata[2], rdata[3])),
            T_AAAA if rdata.len() == 16 => {
                let bytes: [u8; 16] = rdata.try_into().unwrap();
                RecordData::Aaaa(Ipv6Addr::from(bytes))
            }
            T_TXT => {
                let mut txt = HashMap::new();
                let mut i = 0usize;
                while i < rdata.len() {
                    let ln = rdata[i] as usize;
                    i += 1;
                    if i + ln > rdata.len() {
                        break;
                    }
                    let item = String::from_utf8_lossy(&rdata[i..i + ln]).into_owned();
                    i += ln;
                    if let Some((k, v)) = item.split_once('=') {
                        txt.insert(k.to_string(), v.to_string());
                    }
                }
                RecordData::Txt(txt)
            }
            _ => RecordData::Raw(rdata.to_vec()),
        };
        records.push(Record { name, rtype, ttl, data });
    }
    records
}

#[derive(Debug, Clone, PartialEq)]
pub struct Endpoint {
    pub service: String,
    pub instance: String,
    pub host: Option<String>,
    pub port: Option<u16>,
    pub addresses: Vec<String>,
}

impl Endpoint {
    /// "host:port" using the first resolved A/AAAA address when present.
    pub fn address(&self) -> Option<String> {
        match (&self.host, self.port) {
            (Some(h), Some(p)) => Some(format!("{h}:{p}")),
            _ => None,
        }
    }
}

fn setsockopt_int(fd: i32, level: i32, name: i32, value: i32) {
    unsafe {
        libc::setsockopt(
            fd,
            level,
            name,
            &value as *const i32 as *const libc::c_void,
            std::mem::size_of::<i32>() as libc::socklen_t,
        );
    }
}

/// One-shot mDNS discovery: one query burst, then listen until timeout.
///
/// Live lessons from the Python bench (Galaxy S23 Ultra, 2026-12-02):
/// - Joining the multicast group is required; Android often answers the
///   group, not unicast, despite the QU bit.
/// - Do NOT re-send the same query periodically: duplicate-question
///   suppression makes Android's responder go quiet. A single *different*
///   follow-up question (SRV for a discovered instance) is fine.
/// - The responder is intermittent (~2/3 of attempts): callers should
///   retry whole `discover` calls, not hammer queries inside one call.
pub fn discover(timeout: Duration, services: &[&str]) -> Result<Vec<Endpoint>> {
    let sock = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, MDNS_PORT))?;
    setsockopt_int(sock.as_raw_fd(), libc::SOL_SOCKET, libc::SO_REUSEADDR, 1);
    #[cfg(target_os = "linux")]
    setsockopt_int(sock.as_raw_fd(), libc::SOL_SOCKET, libc::SO_REUSEPORT, 1);
    setsockopt_int(sock.as_raw_fd(), libc::IPPROTO_IP, libc::IP_MULTICAST_TTL, 255);
    // Membership must be requested AFTER bind on some stacks; std's
    // join_multicast_v4 issues IP_ADD_MEMBERSHIP for us.
    let _ = sock.join_multicast_v4(&MDNS_ADDR, &Ipv4Addr::UNSPECIFIED);
    sock.set_read_timeout(Some(Duration::from_millis(500)))?;

    for svc in services {
        sock.send_to(&build_query(svc, T_PTR), (MDNS_ADDR, MDNS_PORT))?;
    }

    let mut instances: HashMap<String, Endpoint> = HashMap::new();
    let mut srv_by_instance: HashMap<String, (String, u16)> = HashMap::new();
    let mut addr_by_host: HashMap<String, Vec<String>> = HashMap::new();
    let mut srv_queried: HashSet<String> = HashSet::new();
    let deadline = Instant::now() + timeout;
    let mut buf = [0u8; 65536];

    while Instant::now() < deadline {
        for fqdn in instances.keys() {
            if !srv_by_instance.contains_key(fqdn) && srv_queried.insert(fqdn.clone()) {
                let _ = sock.send_to(&build_query(fqdn, T_SRV), (MDNS_ADDR, MDNS_PORT));
            }
        }
        let (n, _src) = match sock.recv_from(&mut buf) {
            Ok(v) => v,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock || e.kind() == io::ErrorKind::TimedOut => continue,
            Err(_) => break,
        };
        for rec in parse_message(&buf[..n]) {
            match &rec.data {
                RecordData::Ptr(instance) => {
                    if services.contains(&rec.name.as_str()) && !instances.contains_key(instance) {
                        instances.insert(
                            instance.clone(),
                            Endpoint {
                                service: rec.name.clone(),
                                instance: instance.clone(),
                                host: None,
                                port: None,
                                addresses: Vec::new(),
                            },
                        );
                    }
                }
                RecordData::Srv { host, port } => {
                    srv_by_instance.insert(rec.name.clone(), (host.clone(), *port));
                }
                RecordData::A(ip) => {
                    addr_by_host.entry(rec.name.clone()).or_default().push(ip.to_string());
                }
                RecordData::Aaaa(ip) => {
                    addr_by_host.entry(rec.name.clone()).or_default().push(ip.to_string());
                }
                _ => {}
            }
        }
    }

    let mut out = Vec::new();
    for (fqdn, mut ep) in instances {
        if let Some((host, port)) = srv_by_instance.get(&fqdn) {
            ep.port = Some(*port);
            ep.addresses = addr_by_host.get(host).cloned().unwrap_or_default();
            ep.host = Some(ep.addresses.first().cloned().unwrap_or_else(|| host.clone()));
        }
        out.push(ep);
    }
    Ok(out)
}
