import Foundation
import AppKit
import Carbon.HIToolbox
import CoreProtocol
import DeXMedia
import CoreInput

var passed = 0
var failed = 0

@MainActor
func expect(_ condition: @autoclosure () -> Bool, _ message: String) {
    if condition() {
        passed += 1
        print("  ✓ \(message)")
    } else {
        failed += 1
        fputs("  ✗ FAILED: \(message)\n", stderr)
    }
}

print("Running DeXMonitor Self-Test Suite...")

// 1. Fragmented & coalesced TCP frame decoding
do {
    let f1 = PacketFrame(channel: .video, flags: [.hevc, .keyframe], timestampUs: 123456, payload: Data([1, 2, 3, 4, 5]))
    let f2 = PacketFrame(channel: .control, flags: [.urgent], timestampUs: 789012, payload: Data("hello".utf8))
    let combined = f1.encode() + f2.encode()
    let decoder = FrameDecoder()
    var decoded: [PacketFrame] = []
    for byte in combined {
        decoded.append(contentsOf: try decoder.append(Data([byte])))
    }
    expect(decoded == [f1, f2], "Fragmented & coalesced FrameDecoder byte-by-byte roundtrip")
} catch {
    expect(false, "Unexpected error in FrameDecoder: \(error)")
}

// 2. Invalid magic guard
do {
    let decoder = FrameDecoder()
    let bad = Data([0x00, 0x00, 0x01, 0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])
    _ = try decoder.append(bad)
    expect(false, "Invalid magic should throw")
} catch let err as FrameDecoderError {
    expect(err == .invalidMagic(0x0000), "Invalid magic throws FrameDecoderError.invalidMagic")
} catch {
    expect(false, "Unexpected error type: \(error)")
}

// 3. Handshake roundtrip
do {
    let original = HandshakeMessage(
        codec: .hevc,
        displayId: 4,
        width: 2560,
        height: 1600,
        dpi: 220,
        deviceName: "samsung SM-S928B"
    )
    expect(HandshakeMessage.decode(from: original.encodePayload()) == original, "HandshakeMessage roundtrip")
}

// 4. Telemetry roundtrip
do {
    let original = TelemetryMessage(batteryLevel: 87, isCharging: true, fps: 59.8, bitrateKbps: 21400)
    expect(TelemetryMessage.decode(from: original.encodePayload()) == original, "TelemetryMessage roundtrip")
}

// 5. Clipboard roundtrip (UTF-8 + emoji)
do {
    let original = ClipboardMessage(text: "Hola desde Samsung DeX en Mac 🚀")
    expect(ClipboardMessage.decode(from: original.encodePayload()) == original, "ClipboardMessage UTF-8 roundtrip")
}

// 6. Mouse & Keyboard roundtrip
do {
    let mouse = MouseEventMessage(action: .scroll, buttons: [.primary], x: 0.5, y: 0.25, scrollX: -1.5, scrollY: 2.0)
    expect(MouseEventMessage.decode(from: mouse.encodePayload()) == mouse, "MouseEventMessage roundtrip")

    let key = KeyboardEventMessage(action: .down, androidKeyCode: 31, metaState: KeyCodeMapper.metaCtrlOn, repeatCount: 0)
    expect(KeyboardEventMessage.decode(from: key.encodePayload()) == key, "KeyboardEventMessage roundtrip")
}

// 7. Annex-B NALU parser + HVCC length-prefixed conversion
do {
    let stream = Data([0x00, 0x00, 0x00, 0x01, 0x40, 0x01, 0xAA, 0x00, 0x00, 0x01, 0x42, 0x01, 0xBB])
    let nalus = AnnexBParser.splitNALUs(from: stream)
    expect(nalus.count == 2, "AnnexBParser splits 4-byte and 3-byte start codes")
    expect(AnnexBParser.hevcNALType(nalus[0]) == 32 && AnnexBParser.hevcNALType(nalus[1]) == 33, "HEVC VPS/SPS NAL type detection")

    let hvcc = AnnexBParser.toLengthPrefixed(nalus)
    expect(hvcc.readUInt32BE(at: 0) == 3 && hvcc.count == 14, "AnnexBParser HVCC length-prefixed conversion")
}

// 8. macOS -> Android KeyCode & Cmd->Ctrl mapping
do {
    expect(KeyCodeMapper.mapKeyCode(UInt16(kVK_ANSI_C)) == 31, "KeyCodeMapper maps kVK_ANSI_C -> KEYCODE_C (31)")
    expect(KeyCodeMapper.mapKeyCode(UInt16(kVK_Return)) == 66, "KeyCodeMapper maps kVK_Return -> KEYCODE_ENTER (66)")
    let meta = KeyCodeMapper.mapModifiers([.command, .shift], mapCommandToCtrl: true)
    expect(meta == (KeyCodeMapper.metaCtrlOn | KeyCodeMapper.metaShiftOn), "KeyCodeMapper remaps Command -> Ctrl")
}

print("\nResults: \(passed) passed, \(failed) failed.")
exit(failed == 0 ? 0 : 1)
