//! Port of the Swift `DeXMonitorSelfTest` protocol cases (1–6).
//! Cases 7 (Annex-B) and 8 (KeyCodeMapper) belong to the media/input
//! crates of later phases.

use core_protocol::*;

// SelfTest 1: fragmented & coalesced TCP frame decoding, byte by byte.
#[test]
fn fragmented_and_coalesced_frame_decoder() {
    let f1 = Frame::new(CH_VIDEO, FLAG_HEVC | FLAG_KEYFRAME, 123456, vec![1, 2, 3, 4, 5]);
    let f2 = Frame::new(CH_CONTROL, FLAG_URGENT, 789012, b"hello".to_vec());
    let mut combined = f1.encode();
    combined.extend_from_slice(&f2.encode());
    let mut decoder = FrameDecoder::new();
    let mut decoded = Vec::new();
    for byte in &combined {
        decoded.extend(decoder.feed(&[*byte]).unwrap());
    }
    assert_eq!(decoded, vec![f1, f2]);
}

// SelfTest 2: invalid magic guard.
#[test]
fn invalid_magic_throws() {
    let mut decoder = FrameDecoder::new();
    let bad = [0x00u8, 0x00, 0x01, 0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    assert_eq!(decoder.feed(&bad), Err(ProtocolError::InvalidMagic(0x0000)));
}

#[test]
fn unknown_channel_throws() {
    let mut decoder = FrameDecoder::new();
    let mut frame = Frame::new(CH_VIDEO, 0, 0, vec![]).encode();
    frame[2] = 0x7F;
    assert_eq!(decoder.feed(&frame), Err(ProtocolError::UnknownChannel(0x7F)));
}

// SelfTest 3: handshake roundtrip.
#[test]
fn handshake_roundtrip() {
    let original = Handshake {
        version: VERSION,
        codec: CODEC_HEVC,
        display_id: 4,
        width: 2560,
        height: 1600,
        dpi: 220,
        device_name: "samsung SM-S928B".to_string(),
    };
    assert_eq!(Handshake::decode(&original.encode_payload()).unwrap(), original);
}

// SelfTest 4: telemetry roundtrip.
#[test]
fn telemetry_roundtrip() {
    let original = Telemetry { battery: 87, charging: true, fps: 59.8, bitrate_kbps: 21400 };
    assert_eq!(Telemetry::decode(&original.encode_payload()).unwrap(), original);
}

// SelfTest 5: clipboard roundtrip (UTF-8 + emoji).
#[test]
fn clipboard_roundtrip_utf8() {
    let text = "Hola desde Samsung DeX en Mac 🚀";
    assert_eq!(decode_clipboard(&encode_clipboard(text)).unwrap(), text);
}

// SelfTest 6: mouse & keyboard roundtrip.
#[test]
fn mouse_keyboard_roundtrip() {
    // Swift used action .scroll and buttons [.primary]; wire values:
    // mouse payload layout is what matters here.
    let mouse = MouseEvent { action: 3, buttons: 1, x: 0.5, y: 0.25, scroll_x: -1.5, scroll_y: 2.0 };
    assert_eq!(MouseEvent::decode(&mouse.encode_payload()).unwrap(), mouse);

    let key = KeyboardEvent { action: 0, android_keycode: 31, meta_state: 0x1000, repeat: 0 };
    assert_eq!(KeyboardEvent::decode(&key.encode_payload()).unwrap(), key);
}

#[test]
fn presets_match_swift() {
    assert_eq!(PRESETS.len(), 5);
    assert_eq!(PRESETS[0].bitrate_mbps, 14);
    assert_eq!(PRESETS[4].width, 3840);
    assert_eq!(DEFAULT_PRESET.id, "fhd-60");
}
