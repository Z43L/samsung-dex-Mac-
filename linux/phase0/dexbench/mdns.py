"""Minimal DNS-SD / mDNS client — implemented from scratch, stdlib only.

Replaces macOS NWBrowser/Bonjour (CoreDiscovery) without Avahi or any
external tool: sends PTR queries for the Android Wireless Debugging
services to 224.0.0.251:5353 and parses PTR/SRV/A/AAAA/TXT answers,
including DNS name compression.
"""
from __future__ import annotations

import socket
import struct
import time
from dataclasses import dataclass, field

MDNS_ADDR = "224.0.0.251"
MDNS_PORT = 5353

SERVICE_CONNECT = "_adb-tls-connect._tcp.local"
SERVICE_PAIRING = "_adb-tls-pairing._tcp.local"

T_PTR, T_SRV, T_TXT, T_A, T_AAAA = 12, 33, 16, 1, 28


def encode_name(name: str) -> bytes:
    out = bytearray()
    for label in name.rstrip(".").split("."):
        b = label.encode("utf-8")
        out.append(len(b))
        out.extend(b)
    out.append(0)
    return bytes(out)


def build_query(name: str, qtype: int = T_PTR) -> bytes:
    # header: id=0, flags=0, qd=1, an/ns/ar=0 ; QU bit (0x8000) on qclass asks unicast response
    header = struct.pack(">HHHHHH", 0, 0, 1, 0, 0, 0)
    return header + encode_name(name) + struct.pack(">HH", qtype, 0x8001)


def decode_name(msg: bytes, offset: int) -> tuple[str, int]:
    labels: list[str] = []
    jumped = False
    next_offset = offset
    seen = 0
    while True:
        if offset >= len(msg):
            raise ValueError("name out of bounds")
        length = msg[offset]
        if length == 0:
            if not jumped:
                next_offset = offset + 1
            break
        if length & 0xC0 == 0xC0:
            if offset + 1 >= len(msg):
                raise ValueError("bad compression pointer")
            pointer = ((length & 0x3F) << 8) | msg[offset + 1]
            if not jumped:
                next_offset = offset + 2
            offset = pointer
            jumped = True
            seen += 1
            if seen > 20:
                raise ValueError("compression loop")
            continue
        offset += 1
        labels.append(msg[offset:offset + length].decode("utf-8", "replace"))
        offset += length
    return ".".join(labels), next_offset


@dataclass
class Record:
    name: str
    rtype: int
    ttl: int
    data: object  # str for PTR/A/AAAA, tuple(host,port) for SRV, dict for TXT


def parse_message(msg: bytes) -> list[Record]:
    if len(msg) < 12:
        return []
    _id, _flags, qd, an, ns, ar = struct.unpack_from(">HHHHHH", msg, 0)
    offset = 12
    for _ in range(qd):
        _, offset = decode_name(msg, offset)
        offset += 4
    records: list[Record] = []
    for _ in range(an + ns + ar):
        if offset >= len(msg):
            break
        name, offset = decode_name(msg, offset)
        if offset + 10 > len(msg):
            break
        rtype, _rclass, ttl, rdlen = struct.unpack_from(">HHIH", msg, offset)
        offset += 10
        rdata_off = offset
        rdata = msg[offset:offset + rdlen]
        offset += rdlen
        data: object = rdata
        try:
            if rtype == T_PTR:
                data, _ = decode_name(msg, rdata_off)
            elif rtype == T_SRV and len(rdata) >= 6:
                _prio, _weight, port = struct.unpack_from(">HHH", rdata, 0)
                host, _ = decode_name(msg, rdata_off + 6)
                data = (host, port)
            elif rtype == T_A and len(rdata) == 4:
                data = socket.inet_ntop(socket.AF_INET, rdata)
            elif rtype == T_AAAA and len(rdata) == 16:
                data = socket.inet_ntop(socket.AF_INET6, rdata)
            elif rtype == T_TXT:
                txt: dict[str, str] = {}
                i = 0
                while i < len(rdata):
                    ln = rdata[i]
                    i += 1
                    item = rdata[i:i + ln].decode("utf-8", "replace")
                    i += ln
                    if "=" in item:
                        k, v = item.split("=", 1)
                        txt[k] = v
                data = txt
        except (ValueError, struct.error):
            continue
        records.append(Record(name, rtype, ttl, data))
    return records


@dataclass
class Endpoint:
    service: str          # SERVICE_CONNECT or SERVICE_PAIRING
    instance: str         # e.g. "adb-XXXX-YYYY"
    host: str | None = None
    port: int | None = None
    addresses: list[str] = field(default_factory=list)

    @property
    def address(self) -> str | None:
        return f"{self.host}:{self.port}" if self.host and self.port else None


class MdnsError(Exception):
    pass


def discover(timeout: float = 4.0, services=(SERVICE_CONNECT, SERVICE_PAIRING)) -> list[Endpoint]:
    """One-shot mDNS discovery: query, collect answers until timeout."""
    sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM, socket.IPPROTO_UDP)
    sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    if hasattr(socket, "SO_REUSEPORT"):  # coexist with mDNSResponder (macOS) / Avahi (Linux)
        sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEPORT, 1)
    try:
        sock.bind(("", MDNS_PORT))
    except OSError as e:
        sock.close()
        raise MdnsError(f"no se pudo escuchar en el puerto mDNS {MDNS_PORT}: {e}") from e
    sock.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_TTL, struct.pack("B", 255))
    # Join the multicast group: without membership the OS does not deliver
    # multicast responses/announcements (Android's responder often answers
    # to the group, not unicast, despite the QU bit). Caught live 2026-12-02:
    # Bonjour saw the phone, we saw nothing until this was added.
    try:
        membership = socket.inet_aton(MDNS_ADDR) + socket.inet_aton("0.0.0.0")
        sock.setsockopt(socket.IPPROTO_IP, socket.IP_ADD_MEMBERSHIP, membership)
    except OSError:
        pass  # still try: unicast (QU) responses may arrive anyway
    sock.settimeout(0.5)

    def send_queries() -> None:
        for svc in services:
            sock.sendto(build_query(svc), (MDNS_ADDR, MDNS_PORT))

    try:
        send_queries()
    except OSError as e:
        sock.close()
        raise MdnsError(f"no se pudo enviar la consulta multicast a {MDNS_ADDR}: {e}. "
                        "¿Red local con multicast permitido y misma Wi-Fi que el teléfono?") from e

    instances: dict[str, Endpoint] = {}   # instance fqdn -> Endpoint
    srv_by_instance: dict[str, tuple[str, int]] = {}
    addr_by_host: dict[str, list[str]] = {}
    deadline = time.time() + timeout
    srv_queried: set[str] = set()
    # Do NOT re-send the same query periodically: A/B-tested live (2026-12-02,
    # Galaxy S23 Ultra) — re-asking every 1.5 s makes Android's mDNS responder
    # suppress its answer entirely (duplicate-question suppression, RFC 6762).
    # One query burst, then listen. A single *different* follow-up question
    # (SRV for a discovered instance) is fine.
    while time.time() < deadline:
        for fqdn in list(instances):
            if fqdn not in srv_by_instance and fqdn not in srv_queried:
                srv_queried.add(fqdn)
                try:
                    sock.sendto(build_query(fqdn, T_SRV), (MDNS_ADDR, MDNS_PORT))
                except OSError:
                    pass
        try:
            data, _src = sock.recvfrom(65536)
        except socket.timeout:
            continue
        except OSError:
            break
        for rec in parse_message(data):
            if rec.rtype == T_PTR and isinstance(rec.data, str):
                svc = rec.name
                if svc in services and rec.data not in instances:
                    instances[rec.data] = Endpoint(service=svc, instance=rec.data)
            elif rec.rtype == T_SRV and isinstance(rec.data, tuple):
                srv_by_instance[rec.name] = rec.data
            elif rec.rtype in (T_A, T_AAAA) and isinstance(rec.data, str):
                addr_by_host.setdefault(rec.name, []).append(rec.data)
    sock.close()

    for fqdn, ep in instances.items():
        if fqdn in srv_by_instance:
            host, port = srv_by_instance[fqdn]
            ep.port = port
            ep.host = host
            ep.addresses = addr_by_host.get(host, [])
            if ep.addresses:
                ep.host = ep.addresses[0]
    return list(instances.values())
