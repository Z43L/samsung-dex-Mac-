//! Integration: two clients pair by code through the relay and a
//! real protocol-v1 frame crosses the pipe byte-exact both ways.

use core_protocol::{Frame, FrameDecoder, CH_VIDEO, FLAG_HEVC, FLAG_KEYFRAME};
use relay::{channel_code, client_connect, serve, Role};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::Duration;

fn start_relay() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    std::thread::spawn(move || serve(listener));
    addr
}

fn read_exact_timeout(stream: &mut std::net::TcpStream, buf: &mut [u8]) {
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    stream.read_exact(buf).unwrap();
}

#[test]
fn protocol_frame_crosses_relay_both_ways() {
    let addr = start_relay();
    let code = channel_code("483920", 'v');

    // Phone side connects in a thread (client_connect blocks until paired).
    let addr2 = addr.clone();
    let code2 = code.clone();
    let phone = std::thread::spawn(move || client_connect(&addr2, &code2, Role::Phone).unwrap());
    let mut pc = client_connect(&addr, &code, Role::Pc).unwrap();
    let mut phone = phone.join().unwrap();

    // PC -> phone: a video frame, byte-exact through the pipe.
    let frame = Frame::new(CH_VIDEO, FLAG_HEVC | FLAG_KEYFRAME, 123_456, vec![0xAA; 1000]);
    let encoded = frame.encode();
    pc.write_all(&encoded).unwrap();
    let mut got = vec![0u8; encoded.len()];
    read_exact_timeout(&mut phone, &mut got);
    assert_eq!(got, encoded);
    let mut dec = FrameDecoder::new();
    let frames = dec.feed(&got).unwrap();
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].timestamp_us, 123_456);

    // Phone -> PC: reply bytes.
    phone.write_all(b"pong-bytes").unwrap();
    let mut buf = [0u8; 10];
    read_exact_timeout(&mut pc, &mut buf);
    assert_eq!(&buf, b"pong-bytes");
}

#[test]
fn different_codes_do_not_cross() {
    let addr = start_relay();
    // A pc waiting on code A must not pair with a phone on code B:
    // both client_connect calls block, so run them with a timeout
    // pattern — connect phone B, then try reading from a raw socket
    // registered as pc A: it should get nothing (still waiting).
    let mut raw = std::net::TcpStream::connect(&addr).unwrap();
    raw.write_all(b"HELLO 111111v pc\n").unwrap();
    let addr2 = addr.clone();
    let phone_b = std::thread::spawn(move || {
        // This blocks until someone pairs with 222222v; give it a
        // moment then drop by process end of test (detached).
        let _ = client_connect(&addr2, "222222v", Role::Phone);
    });
    raw.set_read_timeout(Some(Duration::from_millis(400))).unwrap();
    let mut buf = [0u8; 16];
    let res = raw.read(&mut buf);
    assert!(res.is_err(), "pc on code A must not receive phone B's pairing");
    drop(phone_b);
}

#[test]
fn same_role_second_registration_rejected() {
    let addr = start_relay();
    let mut first = std::net::TcpStream::connect(&addr).unwrap();
    first.write_all(b"HELLO 555555c phone\n").unwrap();
    std::thread::sleep(Duration::from_millis(100));
    let mut second = std::net::TcpStream::connect(&addr).unwrap();
    second.write_all(b"HELLO 555555c phone\n").unwrap();
    second.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let mut buf = [0u8; 64];
    let n = second.read(&mut buf).unwrap();
    let text = String::from_utf8_lossy(&buf[..n]).to_string();
    assert!(text.contains("ERR"), "second same-role must be rejected, got: {text}");
}

// ---------- WebSocket transport (Fase 5b) ----------

fn start_relay_ws() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    std::thread::spawn(move || relay::ws::serve_ws(listener));
    addr
}

fn ws_client(addr: &str, code: &str, role: &str) -> tungstenite::WebSocket<std::net::TcpStream> {
    let stream = std::net::TcpStream::connect(addr).unwrap();
    let (mut ws, _resp) = tungstenite::client(format!("ws://{addr}/"), stream).unwrap();
    ws.send(tungstenite::Message::Text(format!("HELLO {code} {role}").into())).unwrap();
    ws
}

#[test]
fn ws_pairing_and_binary_pipe() {
    let addr = start_relay_ws();
    let code = channel_code("902104", 'c');
    let addr2 = addr.clone();
    let code2 = code.clone();
    let phone = std::thread::spawn(move || {
        let mut ws = ws_client(&addr2, &code2, "phone");
        // Espera el PAIRED
        loop {
            if let Ok(tungstenite::Message::Text(t)) = ws.read() {
                if t == "PAIRED" { break; }
            }
        }
        ws
    });
    let mut pc = ws_client(&addr, &code, "pc");
    loop {
        if let Ok(tungstenite::Message::Text(t)) = pc.read() {
            if t == "PAIRED" { break; }
        }
    }
    let mut phone = phone.join().unwrap();

    // Frame v1 como mensaje binario, ida y vuelta.
    let frame = Frame::new(CH_VIDEO, FLAG_HEVC | FLAG_KEYFRAME, 777, vec![7u8; 500]);
    let encoded = frame.encode();
    pc.send(tungstenite::Message::Binary(encoded.clone().into())).unwrap();
    match phone.read().unwrap() {
        tungstenite::Message::Binary(data) => assert_eq!(data, encoded),
        other => panic!("esperado binario, llegó {other:?}"),
    }
    phone.send(tungstenite::Message::Binary(vec![1, 2, 3].into())).unwrap();
    match pc.read().unwrap() {
        tungstenite::Message::Binary(data) => assert_eq!(data, vec![1, 2, 3]),
        other => panic!("esperado binario, llegó {other:?}"),
    }
}
