//! Sesión completa a través de un relay WebSocket real, con un
//! "teléfono" simulado al otro lado: handshake, pongs y un frame de
//! vídeo deben llegar a la máquina de estados.

use core_protocol::*;
use session::relay::RelayConnector;
use session::{Event, Session, State};
use std::io::Write;
use std::net::TcpListener;
use std::time::{Duration, Instant};

fn start_ws_relay() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    std::thread::spawn(move || relay::ws::serve_ws(listener));
    addr
}

/// El lado "teléfono": se empareja en ambos canales, manda el
/// handshake por control, responde pings con pongs y emite un frame
/// de vídeo. Corre en su propio hilo.
fn fake_phone(addr: String, code: String) {
    let connect = |suffix: char| {
        let stream = std::net::TcpStream::connect(&addr).unwrap();
        let (mut ws, _) = tungstenite::client(format!("ws://{addr}/"), stream).unwrap();
        ws.send(tungstenite::Message::Text(format!("HELLO {code}{suffix} phone").into())).unwrap();
        // espera PAIRED
        loop {
            if let Ok(tungstenite::Message::Text(t)) = ws.read() {
                if t == "PAIRED" { break; }
            }
        }
        ws.get_mut().set_read_timeout(Some(Duration::from_millis(50))).ok();
        ws
    };
    let mut video = connect('v');
    let mut control = connect('c');

    // Handshake por el canal de control.
    let hs = Handshake {
        version: 1,
        codec: CODEC_HEVC,
        display_id: 3,
        width: 1920,
        height: 1080,
        dpi: 160,
        device_name: "samsung SM-S918B".into(),
    };
    let hs_frame = Frame::new(CH_CONTROL, 0, 0, hs.encode_payload());
    control.send(tungstenite::Message::Binary(hs_frame.encode().into())).unwrap();

    // Un frame de vídeo inicial.
    let vf = Frame::new(CH_VIDEO, FLAG_HEVC | FLAG_KEYFRAME, 42, vec![9u8; 64]);
    video.send(tungstenite::Message::Binary(vf.encode().into())).unwrap();

    // Bucle de pongs durante 3 s.
    let start = Instant::now();
    let mut dec = FrameDecoder::new();
    while start.elapsed() < Duration::from_secs(3) {
        // Como un encoder real: frames de vídeo continuos.
        let vf = Frame::new(CH_VIDEO, FLAG_HEVC, 43, vec![8u8; 32]);
        let _ = video.send(tungstenite::Message::Binary(vf.encode().into()));
        if let Ok(tungstenite::Message::Binary(data)) = control.read() {
            for f in dec.feed(&data).unwrap_or_default() {
                if f.channel == CH_CONTROL
                    && f.payload.first() == Some(&CTRL_COMMAND)
                    && f.payload.get(1) == Some(&CMD_PING)
                {
                    let pong = Frame::new(CH_CONTROL, FLAG_URGENT, 0, encode_command(CMD_PONG));
                    let _ = control.send(tungstenite::Message::Binary(pong.encode().into()));
                }
            }
        }
    }
    let _ = std::io::stdout().flush();
}

#[test]
fn session_over_ws_relay() {
    let addr = start_ws_relay();
    let code = "135790".to_string();
    let phone = {
        let a = addr.clone();
        let c = code.clone();
        std::thread::spawn(move || fake_phone(a, c))
    };

    let connector = RelayConnector { base_url: format!("ws://{addr}"), code: code.clone() };
    let mut s = Session::new(connector, 0);
    let t0 = Instant::now();
    s.start(t0);
    assert_eq!(s.state(), State::Connected);

    // Dar tiempo a que lleguen vídeo y pongs.
    let mut saw_video = false;
    let mut saw_rtt = false;
    for i in 0..40 {
        s.tick(t0 + Duration::from_millis(100 * i));
        std::thread::sleep(Duration::from_millis(30));
        for ev in s.drain_events() {
            match ev {
                Event::VideoFrame(_) => saw_video = true,
                Event::Rtt(_) => saw_rtt = true,
                _ => {}
            }
        }
        if saw_video && saw_rtt {
            break;
        }
    }
    assert!(saw_video, "el frame de vídeo debe cruzar el relay");
    assert!(saw_rtt, "ping/pong debe cruzar el relay");
    assert_eq!(s.state(), State::Connected);
    let _ = phone.join();
}
