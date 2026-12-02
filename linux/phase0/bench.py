#!/usr/bin/env python3
"""DeXMonitor Fase 0 — banco de pruebas Wi-Fi (stdlib + adb vendorizado).

Uso:
  python3 bench.py doctor
  python3 bench.py discover [--timeout 6]
  python3 bench.py devices
  python3 bench.py pair <ip> <puerto> <codigo>
  python3 bench.py connect <ip> <puerto>
  python3 bench.py session <serial> [--seconds 15] [--capture out.h265]
  python3 bench.py fake-session [--seconds 5]   # E2E sin teléfono (servidor falso)
"""
from __future__ import annotations

import argparse
import sys
import threading
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from dexbench import adb as adb_mod          # noqa: E402
from dexbench import mdns as mdns_mod        # noqa: E402
from dexbench.session import Session         # noqa: E402


def cmd_doctor(_args) -> int:
    ok = True
    try:
        adb = adb_mod.Adb()
        print(f"[OK] adb vendorizado: {adb.path}")
        print(f"     {adb_mod.Adb().version()}")
    except Exception as e:  # noqa: BLE001
        ok = False
        print(f"[FALLO] adb: {e}")
    try:
        dex = adb_mod.dex_server_path()
        print(f"[OK] dex-server.dex del proyecto: {dex} ({dex.stat().st_size} bytes)")
    except Exception as e:  # noqa: BLE001
        ok = False
        print(f"[FALLO] dex: {e}")
    import shutil
    sys_adb = shutil.which("adb")
    print(f"[info] adb en PATH del sistema: {sys_adb or 'ninguno'} (la regla del proyecto lo ignora)")
    return 0 if ok else 1


def cmd_discover(args) -> int:
    print("Buscando por mDNS (DNS-SD propio, sin Avahi) ...")
    try:
        eps = mdns_mod.discover(timeout=args.timeout)
    except mdns_mod.MdnsError as e:
        print(f"[FALLO] {e}")
        return 1
    if not eps:
        print("Sin dispositivos. ¿Depuración inalámbrica activa y misma red Wi-Fi?")
        return 1
    for ep in eps:
        kind = "connect" if ep.service == mdns_mod.SERVICE_CONNECT else "pairing"
        print(f"- [{kind}] {ep.instance} -> {ep.address or '(sin resolver)'}")
    return 0


def cmd_devices(_args) -> int:
    adb = adb_mod.Adb()
    devs = adb.devices()
    if not devs:
        print("Ningún dispositivo ADB (ni USB ni Wi-Fi).")
        return 1
    for d in devs:
        print(f"- {d.serial}  {d.state}  {d.model}  {'Wi-Fi' if d.is_wireless else 'USB'}")
    return 0


def cmd_pair(args) -> int:
    print(adb_mod.Adb().pair(args.host, args.port, args.code))
    return 0


def cmd_connect(args) -> int:
    print(adb_mod.Adb().connect(args.host, args.port))
    return 0


def _report(stats, seconds: float) -> None:
    hs = stats.handshake
    if hs:
        print(f"Handshake: {hs.device_name} · display {hs.display_id} · "
              f"{hs.width}x{hs.height}@{hs.dpi}dpi · {hs.codec_name} · protocolo v{hs.version}")
    else:
        print("Handshake: NO recibido")
    print(f"Vídeo: {stats.video_frames} frames ({stats.video_bytes} bytes en {seconds:.0f}s, "
          f"{stats.config_frames} config, {stats.keyframes} keyframes)")
    print(f"Audio: {stats.audio_frames} frames · Pongs: {stats.pongs} · RTT último: {stats.last_rtt_ms}")
    if stats.telemetry:
        t = stats.telemetry[-1]
        print(f"Telemetría (última de {len(stats.telemetry)}): batería {t.battery}% "
              f"{'cargando' if t.charging else ''} · {t.fps} fps · {t.bitrate_kbps} kbps")


def cmd_session(args) -> int:
    adb = adb_mod.Adb()
    print(f"Desplegando servidor en {args.serial} (perfil FHD 14 Mbps HEVC) ...")
    proc = adb.deploy_and_launch(args.serial)
    try:
        session = Session(capture_path=Path(args.capture) if args.capture else None)
        session.connect()
        stats = session.run(duration=args.seconds)
        _report(stats, args.seconds)
        return 0 if stats.handshake else 1
    finally:
        proc.terminate()
        adb.cleanup(args.serial)


def cmd_fake_session(args) -> int:
    from dexbench.fake_server import FakeServer
    server = FakeServer()
    t = threading.Thread(target=server.serve_once, daemon=True)
    t.start()
    import time
    time.sleep(0.4)
    session = Session(capture_path=Path(args.capture) if args.capture else None)
    session.connect()
    stats = session.run(duration=args.seconds)
    server.stop()
    _report(stats, args.seconds)
    good = (stats.handshake is not None and stats.video_frames > 10
            and stats.config_frames >= 1 and stats.keyframes >= 1 and stats.pongs >= 1)
    print("E2E sin teléfono:", "PASS" if good else "FAIL")
    return 0 if good else 1


def main() -> int:
    ap = argparse.ArgumentParser(description="DeXMonitor Fase 0 — banco de pruebas")
    sub = ap.add_subparsers(dest="cmd", required=True)
    sub.add_parser("doctor").set_defaults(fn=cmd_doctor)
    d = sub.add_parser("discover")
    d.add_argument("--timeout", type=float, default=5.0)
    d.set_defaults(fn=cmd_discover)
    sub.add_parser("devices").set_defaults(fn=cmd_devices)
    p = sub.add_parser("pair")
    p.add_argument("host"); p.add_argument("port", type=int); p.add_argument("code")
    p.set_defaults(fn=cmd_pair)
    c = sub.add_parser("connect")
    c.add_argument("host"); c.add_argument("port", type=int)
    c.set_defaults(fn=cmd_connect)
    s = sub.add_parser("session")
    s.add_argument("serial"); s.add_argument("--seconds", type=float, default=15.0)
    s.add_argument("--capture")
    s.set_defaults(fn=cmd_session)
    f = sub.add_parser("fake-session")
    f.add_argument("--seconds", type=float, default=5.0)
    f.add_argument("--capture")
    f.set_defaults(fn=cmd_fake_session)
    args = ap.parse_args()
    return args.fn(args)


if __name__ == "__main__":
    raise SystemExit(main())
