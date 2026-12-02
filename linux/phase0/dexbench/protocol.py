"""DeXMonitor binary protocol v1 — pure-stdlib Python port.

Faithful translation of:
  macOS/Sources/CoreProtocol/Packet.swift + Messages.swift
  android-server/.../protocol/Protocol.java
Spec: docs/protocol.md
"""
from __future__ import annotations

import struct
import time
from dataclasses import dataclass

MAGIC = 0x4458  # "DX"
HEADER_SIZE = 16
VERSION = 1
MAX_PAYLOAD = 16 * 1024 * 1024

CH_VIDEO = 0x01
CH_AUDIO = 0x02
CH_INPUT = 0x03
CH_CONTROL = 0x04
CHANNELS = {CH_VIDEO: "video", CH_AUDIO: "audio", CH_INPUT: "input", CH_CONTROL: "control"}

FLAG_CONFIG = 1 << 0
FLAG_KEYFRAME = 1 << 1
FLAG_HEVC = 1 << 2
FLAG_URGENT = 1 << 3

CODEC_H264 = 0x01
CODEC_HEVC = 0x02

CTRL_HANDSHAKE = 0x01
CTRL_TELEMETRY = 0x02
CTRL_CLIPBOARD = 0x03
CTRL_COMMAND = 0x04

CMD_REQUEST_KEYFRAME = 0x01
CMD_SCREEN_OFF = 0x02
CMD_SCREEN_ON = 0x03
CMD_NAV_BACK = 0x04
CMD_NAV_HOME = 0x05
CMD_NAV_RECENTS = 0x06
CMD_PING = 0x07
CMD_PONG = 0x08

INPUT_MOUSE = 0x01
INPUT_KEYBOARD = 0x02

_HEADER = struct.Struct(">HBBqI")  # magic, channel, flags, timestampUs, payloadLen


def now_us() -> int:
    return int(time.time() * 1_000_000)


@dataclass
class Frame:
    channel: int
    flags: int
    timestamp_us: int
    payload: bytes

    def encode(self) -> bytes:
        return _HEADER.pack(MAGIC, self.channel, self.flags, self.timestamp_us, len(self.payload)) + self.payload


class ProtocolError(Exception):
    pass


class FrameDecoder:
    """Incremental TCP stream decoder (port of Swift FrameDecoder)."""

    def __init__(self) -> None:
        self._buf = bytearray()

    def reset(self) -> None:
        self._buf.clear()

    def feed(self, chunk: bytes) -> list[Frame]:
        if not chunk:
            return []
        self._buf.extend(chunk)
        frames: list[Frame] = []
        while len(self._buf) >= HEADER_SIZE:
            magic, channel, flags, ts, plen = _HEADER.unpack_from(self._buf, 0)
            if magic != MAGIC:
                self._buf.clear()
                raise ProtocolError(f"invalid magic 0x{magic:04x}")
            if channel not in CHANNELS:
                self._buf.clear()
                raise ProtocolError(f"unknown channel 0x{channel:02x}")
            if plen > MAX_PAYLOAD:
                self._buf.clear()
                raise ProtocolError(f"payload too large: {plen}")
            total = HEADER_SIZE + plen
            if len(self._buf) < total:
                break
            payload = bytes(self._buf[HEADER_SIZE:total])
            frames.append(Frame(channel, flags, ts, payload))
            del self._buf[:total]
        return frames


# ---- Control payloads ----

@dataclass
class Handshake:
    version: int
    codec: int
    display_id: int
    width: int
    height: int
    dpi: int
    device_name: str

    @property
    def codec_name(self) -> str:
        return "HEVC" if self.codec == CODEC_HEVC else "H.264"


def decode_handshake(payload: bytes) -> Handshake:
    if len(payload) < 15 or payload[0] != CTRL_HANDSHAKE:
        raise ProtocolError("not a handshake payload")
    version, codec = payload[1], payload[2]
    display_id, width, height, dpi, name_len = struct.unpack_from(">iHHHH", payload, 3)
    name = payload[15:15 + name_len].decode("utf-8", "replace")
    return Handshake(version, codec, display_id, width, height, dpi, name)


def encode_handshake(codec: int, display_id: int, width: int, height: int, dpi: int, name: str) -> bytes:
    nb = name.encode("utf-8")[:65535]
    return (bytes([CTRL_HANDSHAKE, VERSION, codec])
            + struct.pack(">iHHHH", display_id, width, height, dpi, len(nb)) + nb)


@dataclass
class Telemetry:
    battery: int
    charging: bool
    fps: float
    bitrate_kbps: int


def decode_telemetry(payload: bytes) -> Telemetry:
    if len(payload) < 9 or payload[0] != CTRL_TELEMETRY:
        raise ProtocolError("not a telemetry payload")
    fps_tenths, bitrate = struct.unpack_from(">HI", payload, 3)
    return Telemetry(payload[1], payload[2] != 0, fps_tenths / 10.0, bitrate)


def encode_telemetry(battery: int, charging: bool, fps: float, bitrate_kbps: int) -> bytes:
    return bytes([CTRL_TELEMETRY, max(0, min(100, battery)), 1 if charging else 0]) + \
        struct.pack(">HI", int(round(max(0.0, min(6553.5, fps)) * 10)), max(0, bitrate_kbps))


def encode_command(command: int) -> bytes:
    return bytes([CTRL_COMMAND, command])


def decode_command(payload: bytes) -> int:
    if len(payload) < 2 or payload[0] != CTRL_COMMAND:
        raise ProtocolError("not a command payload")
    return payload[1]


def encode_clipboard(text: str) -> bytes:
    utf8 = text.encode("utf-8")
    return bytes([CTRL_CLIPBOARD]) + struct.pack(">I", len(utf8)) + utf8


def decode_clipboard(payload: bytes) -> str:
    if len(payload) < 5 or payload[0] != CTRL_CLIPBOARD:
        raise ProtocolError("not a clipboard payload")
    (n,) = struct.unpack_from(">I", payload, 1)
    return payload[5:5 + n].decode("utf-8", "replace")


# ---- Input payloads ----

def encode_mouse(action: int, buttons: int, x: float, y: float, scroll_x: float = 0.0, scroll_y: float = 0.0) -> bytes:
    return bytes([INPUT_MOUSE, action]) + struct.pack(">Iffff", buttons, x, y, scroll_x, scroll_y)


def encode_keyboard(action: int, android_keycode: int, meta_state: int, repeat: int = 0) -> bytes:
    return bytes([INPUT_KEYBOARD, action]) + struct.pack(">iiH", android_keycode, meta_state, repeat)
