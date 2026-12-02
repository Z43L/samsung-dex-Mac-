"""Fake DeXMonitor Android server (Python) — mimics Main.java closely
enough to test the bench end-to-end without a phone:
listens on 127.0.0.1:27190 (video) / 27191 (control), accepts video first,
sends handshake on control, streams config+keyframe+delta video frames,
telemetry every 1s and answers PING with PONG on the control channel.
"""
from __future__ import annotations

import socket
import threading
import time

from . import protocol as P

# Minimal Annex-B style payloads (fake NALUs; content only needs to round-trip)
CONFIG_PAYLOAD = b"\x00\x00\x00\x01\x40\x01\x0c\x01\xff\xff" + b"FAKECONFIG" * 4
KEYFRAME_PAYLOAD = b"\x00\x00\x00\x01\x42\x01\x01" + b"K" * 4096
DELTA_PAYLOAD = b"\x00\x00\x00\x01\x42\x01\x02" + b"d" * 1024


class FakeServer:
    def __init__(self, host: str = "127.0.0.1", video_port: int = 27190, control_port: int = 27191):
        self.host, self.video_port, self.control_port = host, video_port, control_port
        self._stop = threading.Event()

    def serve_once(self) -> None:
        v_srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        v_srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        v_srv.bind((self.host, self.video_port))
        v_srv.listen(1)
        c_srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        c_srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        c_srv.bind((self.host, self.control_port))
        c_srv.listen(1)
        print(f"FAKE_READY video={self.video_port} control={self.control_port}", flush=True)
        video, _ = v_srv.accept()
        video.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        control, _ = c_srv.accept()
        control.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)

        def send(sock: socket.socket, frame: P.Frame) -> None:
            sock.sendall(frame.encode())

        # handshake first, as Main.java does
        send(control, P.Frame(P.CH_CONTROL, P.FLAG_URGENT, P.now_us(),
                              P.encode_handshake(P.CODEC_HEVC, 7, 1920, 1080, 160, "Samsung SM-S918B")))

        def video_loop() -> None:
            send(video, P.Frame(P.CH_VIDEO, P.FLAG_CONFIG | P.FLAG_HEVC, P.now_us(), CONFIG_PAYLOAD))
            send(video, P.Frame(P.CH_VIDEO, P.FLAG_KEYFRAME | P.FLAG_HEVC, P.now_us(), KEYFRAME_PAYLOAD))
            while not self._stop.is_set():
                send(video, P.Frame(P.CH_VIDEO, P.FLAG_HEVC, P.now_us(), DELTA_PAYLOAD))
                time.sleep(1 / 30)

        def telemetry_loop() -> None:
            while not self._stop.is_set():
                send(control, P.Frame(P.CH_CONTROL, 0, P.now_us(),
                                      P.encode_telemetry(87, True, 59.9, 13800)))
                time.sleep(1.0)

        def control_reader() -> None:
            decoder = P.FrameDecoder()
            while not self._stop.is_set():
                try:
                    chunk = control.recv(65536)
                except OSError:
                    break
                if not chunk:
                    break
                for f in decoder.feed(chunk):
                    if f.channel == P.CH_INPUT:
                        continue
                    if f.payload and f.payload[0] == P.CTRL_COMMAND and P.decode_command(f.payload) == P.CMD_PING:
                        send(control, P.Frame(P.CH_CONTROL, 0, P.now_us(), P.encode_command(P.CMD_PONG)))

        threads = [threading.Thread(target=video_loop, daemon=True),
                   threading.Thread(target=telemetry_loop, daemon=True),
                   threading.Thread(target=control_reader, daemon=True)]
        for t in threads:
            t.start()
        for t in threads:
            t.join(timeout=30)
        video.close(); control.close(); v_srv.close(); c_srv.close()

    def stop(self) -> None:
        self._stop.set()
