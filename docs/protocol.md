# DeXMonitor Binary Protocol Specification (v1)

## Transport Architecture

DeXMonitor uses **two dedicated low-latency TCP channels** (`TCP_NODELAY = 1`) tunneled over Wireless ADB (`adb forward`):

1. **Video Channel (Socket 1):** Unidirectional `Android → macOS`. Carries HEVC (H.265) or AVC (H.264) Annex-B NALUs and codec config (`VPS/SPS/PPS`) so video frames never block input events.
2. **Control / Audio / Input Channel (Socket 2):** Bidirectional `macOS ↔ Android`. Carries:
   - `macOS → Android`: Mouse/Trackpad events, Keyboard events, Clipboard updates, Display/Power commands (screen off/on, request IDR keyframe, resize).
   - `Android → macOS`: Audio stream packets (PCM 16-bit 48kHz stereo / Opus), Clipboard updates, Telemetry (battery %, charging, display ID, FPS, bitrate).

---

## Frame Envelope (16-byte Big-Endian Header)

Every packet on both sockets uses the same 16-byte header:

```text
 0                   1                   2                   3
 0 1 2 3 4 5 6 7 8 9 0 1 2 3 4 5 6 7 8 9 0 1 2 3 4 5 6 7 8 9 0 1
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|         Magic (0x4458)        |    Channel    |     Flags     |
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|                                                               |
+                   Timestamp (Int64, µs)                       +
|                                                               |
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|                     Payload Length (UInt32)                   |
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|                        Payload (N bytes)                      |
...
```

### Channels
- `0x01` — `video`: Encoded Annex-B H.265/H.264 frame or codec config
- `0x02` — `audio`: PCM 48kHz 16-bit stereo audio frames
- `0x03` — `input`: Mouse, scroll, or keyboard input event
- `0x04` — `control`: Handshake, telemetry, clipboard, power/display control

### Flags (Bitmask)
- `0x01` (`config`): Codec configuration packet (`VPS/SPS/PPS`)
- `0x02` (`keyframe`): IDR / Sync frame
- `0x04` (`hevc`): Video stream uses H.265/HEVC (unset = H.264/AVC)
- `0x08` (`urgent`): Immediate dispatch

---

## Payload Formats (Big-Endian)

### 1. Handshake (`Channel = 0x04`, `SubType = 0x01`)
Sent by Android immediately after connecting on the Control socket:
- `subType` (`UInt8` = `0x01`)
- `protocolVersion` (`UInt8` = `0x01`)
- `codec` (`UInt8`: `0x01` = H.264, `0x02` = H.265/HEVC)
- `displayId` (`Int32`)
- `width` (`UInt16`)
- `height` (`UInt16`)
- `dpi` (`UInt16`)
- `deviceNameLen` (`UInt16`) + UTF-8 `deviceName`

### 2. Telemetry (`Channel = 0x04`, `SubType = 0x02`)
- `subType` (`UInt8` = `0x02`)
- `batteryLevel` (`UInt8`, 0–100)
- `isCharging` (`UInt8`, 0 or 1)
- `fps` (`UInt16`, fps × 10)
- `bitrateKbps` (`UInt32`)

### 3. Clipboard (`Channel = 0x04`, `SubType = 0x03`)
- `subType` (`UInt8` = `0x03`)
- `textLength` (`UInt32`) + UTF-8 text

### 4. Device Command (`Channel = 0x04`, `SubType = 0x04`)
- `subType` (`UInt8` = `0x04`)
- `command` (`UInt8`):
  - `0x01` = Request Keyframe (IDR)
  - `0x02` = Physical Screen Off
  - `0x03` = Physical Screen On
  - `0x04` = Navigate Back
  - `0x05` = Navigate Home
  - `0x06` = Toggle Recents / App Overview
  - `0x07` = Ping (echoed as Pong `0x08` with same timestamp)
  - `0x08` = Pong

### 5. Input Events (`Channel = 0x03`)
#### Mouse Event (`inputType = 0x01`)
- `inputType` (`UInt8` = `0x01`)
- `action` (`UInt8`: `0` = move/hover, `1` = down, `2` = up, `3` = scroll)
- `buttons` (`UInt32` bitmask: `1` = primary, `2` = secondary, `4` = middle)
- `x` (`Float32`, normalized `0.0...1.0` relative to virtual display width)
- `y` (`Float32`, normalized `0.0...1.0` relative to virtual display height)
- `scrollX` (`Float32`, scroll delta)
- `scrollY` (`Float32`, scroll delta)

#### Keyboard Event (`inputType = 0x02`)
- `inputType` (`UInt8` = `0x02`)
- `action` (`UInt8`: `0` = down, `1` = up)
- `androidKeyCode` (`Int32`)
- `metaState` (`Int32`, Android `KeyEvent.META_*` bitmask)
- `repeatCount` (`UInt16`)
