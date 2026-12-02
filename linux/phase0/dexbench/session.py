"""Session client: connects the two TCP channels (video first, then
control — the Android server accepts in that order), reads the handshake,
tracks telemetry, answers/needs ping-pong RTT and dumps video payloads
(Annex-B) to a capture file for offline inspection.
"""
from __future__ import annotations

import socket
import threading
import time
from dataclasses import dataclass, field
from pathlib import Path

from . import protocol as P


@dataclass
class SessionStats:
    handshake: P.Handshake | None = None
    video_frames: int = 0
    video_bytes: int = 0
    config_frames: int = 0
    keyframes: int = 0
    audio_frames: int = 0
    telemetry: list[P.Telemetry] = field(default_factory=list)
    pongs: int = 0
    last_rtt_ms: float | None = None


class Session:
    def __init__(self, host: str = "127.0.0.1", video_port: int = 27190, control_port: int = 27191,
                 capture_path: Path | None = None):
        self.host, self.video_port, self.control_port = host, video_port, control_port
        self.stats = SessionStats()
        self._video: socket.socket | None = None
        self._control: socket.socket | None = None
        self._stop = threading.Event()
        self._ping_sent_at: float | None = None
        self._capture = open(capture_path, "wb") if capture_path else None

    def connect(self, timeout: float = 10.0) -> None:
        self._video = socket.create_connection((self.host, self.video_port), timeout=timeout)
        self._video.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        time.sleep(0.15)  # stagger, as StreamClient does
        self._control = socket.create_connection((self.host, self.control_port), timeout=timeout)
        self._control.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)

    def send_command(self, command: int) -> None:
        assert self._control is not None
        frame = P.Frame(P.CH_CONTROL, P.FLAG_URGENT, P.now_us(), P.encode_command(command))
        self._control.sendall(frame.encode())

    def send_ping(self) -> None:
        self._ping_sent_at = time.monotonic()
        self.send_command(P.CMD_PING)

    def _reader(self, sock: socket.socket, is_video: bool) -> None:
        decoder = P.FrameDecoder()
        while not self._stop.is_set():
            try:
                chunk = sock.recv(65536)
            except OSError:
                break
            if not chunk:
                break
            try:
                frames = decoder.feed(chunk)
            except P.ProtocolError:
                break
            for f in frames:
                self._handle(f, is_video)

    def _handle(self, f: P.Frame, is_video: bool) -> None:
        s = self.stats
        if is_video or f.channel == P.CH_VIDEO:
            s.video_frames += 1
            s.video_bytes += len(f.payload)
            if f.flags & P.FLAG_CONFIG:
                s.config_frames += 1
            if f.flags & P.FLAG_KEYFRAME:
                s.keyframes += 1
            if self._capture:
                self._capture.write(f.payload)
                self._capture.flush()
        elif f.channel == P.CH_AUDIO:
            s.audio_frames += 1
        elif f.channel == P.CH_CONTROL and f.payload:
            sub = f.payload[0]
            if sub == P.CTRL_HANDSHAKE:
                s.handshake = P.decode_handshake(f.payload)
            elif sub == P.CTRL_TELEMETRY:
                s.telemetry.append(P.decode_telemetry(f.payload))
            elif sub == P.CTRL_COMMAND and len(f.payload) >= 2 and f.payload[1] == P.CMD_PONG:
                s.pongs += 1
                if self._ping_sent_at is not None:
                    s.last_rtt_ms = (time.monotonic() - self._ping_sent_at) * 1000.0

    def run(self, duration: float = 10.0, ping_interval: float = 2.0) -> SessionStats:
        assert self._video is not None and self._control is not None
        threads = [
            threading.Thread(target=self._reader, args=(self._video, True), daemon=True),
            threading.Thread(target=self._reader, args=(self._control, False), daemon=True),
        ]
        for t in threads:
            t.start()
        deadline = time.monotonic() + duration
        next_ping = time.monotonic() + 0.5
        while time.monotonic() < deadline:
            if time.monotonic() >= next_ping:
                self.send_ping()
                next_ping = time.monotonic() + ping_interval
            time.sleep(0.05)
        self.close()
        return self.stats

    def close(self) -> None:
        self._stop.set()
        for sock in (self._video, self._control):
            if sock is not None:
                try:
                    sock.close()
                except OSError:
                    pass
        if self._capture:
            self._capture.close()
            self._capture = None
