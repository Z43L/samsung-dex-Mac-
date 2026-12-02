"""Tests Fase 0: protocolo (vectores compatibles con Swift/Java) y mDNS."""
import struct
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from dexbench import protocol as P          # noqa: E402
from dexbench import mdns as M              # noqa: E402


class TestProtocol(unittest.TestCase):
    def test_frame_roundtrip_split_feeds(self):
        payload = P.encode_handshake(P.CODEC_HEVC, 3, 2560, 1600, 220, "Samsung SM-S928B")
        frame = P.Frame(P.CH_CONTROL, P.FLAG_URGENT, 123456789, payload)
        raw = frame.encode()
        # cabecera exacta: magic DX, canal, flags, ts, len — todo big-endian
        self.assertEqual(raw[:2], b"\x44\x58")
        self.assertEqual(struct.unpack_from(">qI", raw, 4), (123456789, len(payload)))
        dec = P.FrameDecoder()
        out = []
        for i in range(0, len(raw), 7):  # trozos arbitrarios, como TCP real
            out.extend(dec.feed(raw[i:i + 7]))
        self.assertEqual(len(out), 1)
        self.assertEqual(out[0], frame)
        hs = P.decode_handshake(out[0].payload)
        self.assertEqual((hs.codec, hs.display_id, hs.width, hs.height, hs.dpi, hs.device_name),
                         (P.CODEC_HEVC, 3, 2560, 1600, 220, "Samsung SM-S928B"))

    def test_bad_magic_and_oversize(self):
        dec = P.FrameDecoder()
        with self.assertRaises(P.ProtocolError):
            dec.feed(b"\x00\x00" + b"\x01\x00" + b"\x00" * 12)
        dec2 = P.FrameDecoder()
        big = struct.pack(">HBBqI", P.MAGIC, P.CH_VIDEO, 0, 0, P.MAX_PAYLOAD + 1)
        with self.assertRaises(P.ProtocolError):
            dec2.feed(big)

    def test_telemetry_clipboard_command_mouse_keyboard(self):
        t = P.decode_telemetry(P.encode_telemetry(87, True, 59.9, 13800))
        self.assertEqual((t.battery, t.charging, t.fps, t.bitrate_kbps), (87, True, 59.9, 13800))
        self.assertEqual(P.decode_clipboard(P.encode_clipboard("hola DeX")), "hola DeX")
        self.assertEqual(P.decode_command(P.encode_command(P.CMD_PING)), P.CMD_PING)
        mouse = P.encode_mouse(3, 1, 0.5, 0.25, 0.0, -1.0)
        self.assertEqual(len(mouse), 22)
        self.assertEqual(struct.unpack_from(">Iffff", mouse, 2), (1, 0.5, 0.25, 0.0, -1.0))
        kb = P.encode_keyboard(0, 29, 4096, 2)  # KEYCODE_A=29
        self.assertEqual(len(kb), 12)
        self.assertEqual(struct.unpack_from(">iiH", kb, 2), (29, 4096, 2))


def _dns_response() -> bytes:
    """Builds a synthetic mDNS response: PTR -> instance, SRV -> host:port, A -> ip,
    using a compression pointer for the SRV target suffix."""
    header = struct.pack(">HHHHHH", 0, 0x8400, 0, 1, 0, 2)
    # answer: PTR _adb-tls-connect._tcp.local -> adb-XYZ._adb-tls-connect._tcp.local
    ptr_name = M.encode_name(M.SERVICE_CONNECT)
    instance = "adb-R5CX-abc"
    ptr_target = M.encode_name(f"{instance}.{M.SERVICE_CONNECT}")
    answer = ptr_name + struct.pack(">HHIH", M.T_PTR, 0x8001, 120, len(ptr_target)) + ptr_target
    # additional 1: SRV instance... -> SM-S918B.local:37123 ; instance name written
    # as a compression pointer back to the PTR target.
    ptr_target_off = 12 + len(ptr_name) + 10
    srv_name = struct.pack(">H", 0xC000 | ptr_target_off)
    srv_target = M.encode_name("SM-S918B.local")
    srv_rdata = struct.pack(">HHH", 0, 0, 37123) + srv_target
    srv = srv_name + struct.pack(">HHIH", M.T_SRV, 0x8001, 120, len(srv_rdata)) + srv_rdata
    # additional 2: A SM-S918B.local -> 192.168.1.42 ; name via pointer to the SRV target
    srv_start = 12 + len(answer)
    srv_target_off = srv_start + 2 + 10 + 6
    a_name = struct.pack(">H", 0xC000 | srv_target_off)
    a_rdata = bytes([192, 168, 1, 42])
    a_rec = a_name + struct.pack(">HHIH", M.T_A, 0x8001, 120, 4) + a_rdata
    return header + answer + srv + a_rec


class TestMdns(unittest.TestCase):
    def test_parse_response_with_compression(self):
        records = M.parse_message(_dns_response())
        ptr = [r for r in records if r.rtype == M.T_PTR][0]
        self.assertEqual(ptr.data, f"adb-R5CX-abc.{M.SERVICE_CONNECT}")
        srv = [r for r in records if r.rtype == M.T_SRV][0]
        self.assertEqual(srv.data, ("SM-S918B.local", 37123))
        a = [r for r in records if r.rtype == M.T_A][0]
        self.assertEqual(a.data, "192.168.1.42")

    def test_query_shape(self):
        q = M.build_query(M.SERVICE_PAIRING)
        self.assertIn(b"_adb-tls-pairing", q)
        qtype, qclass = struct.unpack_from(">HH", q, len(q) - 4)
        self.assertEqual(qtype, M.T_PTR)
        self.assertEqual(qclass, 0x8001)  # IN class + QU (unicast-response) bit


if __name__ == "__main__":
    unittest.main(verbosity=2)
