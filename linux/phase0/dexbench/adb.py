"""ADB orchestration — VENDOR-ONLY resolution (David's rule).

adb is looked up ONLY in:
  1. alongside the running executable / this project tree (linux/vendor/)
  2. $DEXMONITOR_VENDOR_DIR if explicitly set
Never in PATH, never a system copy. Missing -> hard error.
"""
from __future__ import annotations

import os
import subprocess
from dataclasses import dataclass
from pathlib import Path

PROJECT_ROOT = Path(__file__).resolve().parents[3]  # DeXMonitor/
VENDOR_DIR = PROJECT_ROOT / "linux" / "vendor"
DEX_PATH = PROJECT_ROOT / "android-server" / "build" / "dex-server.dex"
REMOTE_DEX = "/data/local/tmp/dex-server.dex"

VIDEO_PORT = 27190
CONTROL_PORT = 27191


class AdbNotFound(Exception):
    pass


def resolve_adb() -> Path:
    candidates: list[Path] = []
    env_dir = os.environ.get("DEXMONITOR_VENDOR_DIR")
    if env_dir:
        candidates.append(Path(env_dir) / "adb")
    candidates.append(VENDOR_DIR / "adb")
    for c in candidates:
        if c.is_file() and os.access(c, os.X_OK):
            return c
    raise AdbNotFound(
        f"adb vendorizado no encontrado (buscado en: {[str(c) for c in candidates]}). "
        "Regla del proyecto: nunca se usa el adb del sistema.")


def dex_server_path() -> Path:
    if DEX_PATH.is_file():
        return DEX_PATH
    raise AdbNotFound(f"dex-server.dex no encontrado en {DEX_PATH}")


@dataclass
class Device:
    serial: str
    state: str
    model: str = ""

    @property
    def is_wireless(self) -> bool:
        return ":" in self.serial or "_adb-tls-connect" in self.serial


class Adb:
    def __init__(self) -> None:
        self.path = resolve_adb()

    def run(self, args: list[str], timeout: float = 30.0, check: bool = True) -> str:
        proc = subprocess.run([str(self.path), *args], capture_output=True, text=True, timeout=timeout)
        out = (proc.stdout or "") + (proc.stderr or "")
        if check and proc.returncode != 0:
            raise RuntimeError(f"adb {' '.join(args)} -> rc={proc.returncode}: {out.strip()}")
        return out.strip()

    def version(self) -> str:
        return self.run(["version"], check=False).splitlines()[0] if True else ""

    def devices(self) -> list[Device]:
        out = self.run(["devices", "-l"], check=False)
        devs: list[Device] = []
        for line in out.splitlines()[1:]:
            if line.startswith("*"):  # adb daemon chatter ("* daemon started successfully")
                continue
            parts = line.split()
            if len(parts) < 2:
                continue
            model = ""
            for tok in parts[2:]:
                if tok.startswith("model:"):
                    model = tok[6:].replace("_", " ")
            devs.append(Device(parts[0], parts[1], model))
        return devs

    def pair(self, host: str, port: int, code: str) -> str:
        out = self.run(["pair", f"{host}:{port}", code])
        if "failed" in out.lower() or "error" in out.lower():
            raise RuntimeError(f"adb pair falló: {out}")
        return out

    def connect(self, host: str, port: int) -> str:
        out = self.run(["connect", f"{host}:{port}"], check=False)
        if any(w in out.lower() for w in ("failed", "cannot", "unable")):
            raise RuntimeError(f"adb connect falló: {out}")
        return out

    def deploy_and_launch(self, serial: str, width=1920, height=1080, dpi=160, fps=60,
                          bitrate_mbps=14, codec="hevc", audio=True, screen_off=False,
                          ready_timeout: float = 8.0) -> subprocess.Popen:
        """Mirror of ADBManager.deployAndLaunchServer (Swift)."""
        dex = dex_server_path()
        self.run(["-s", serial, "push", str(dex), REMOTE_DEX])
        self.run(["-s", serial, "forward", f"tcp:{VIDEO_PORT}", f"tcp:{VIDEO_PORT}"])
        self.run(["-s", serial, "forward", f"tcp:{CONTROL_PORT}", f"tcp:{CONTROL_PORT}"])
        server_cmd = " ".join([
            f"CLASSPATH={REMOTE_DEX}", "app_process", "/", "com.dexmonitor.server.Main",
            f"--width={width}", f"--height={height}", f"--dpi={dpi}", f"--fps={fps}",
            f"--bitrate={bitrate_mbps}", f"--codec={codec}",
            f"--audio={str(audio).lower()}", f"--screen-off={str(screen_off).lower()}",
            f"--video-port={VIDEO_PORT}", f"--control-port={CONTROL_PORT}",
        ])
        proc = subprocess.Popen([str(self.path), "-s", serial, "shell", server_cmd],
                                stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        import time
        deadline = time.time() + ready_timeout
        logs: list[str] = []
        assert proc.stdout is not None
        while time.time() < deadline:
            line = proc.stdout.readline()
            if not line:
                break
            logs.append(line.rstrip())
            if "DEXMONITOR_READY" in line:
                return proc
        proc.terminate()
        raise RuntimeError("El servidor no dijo DEXMONITOR_READY. Log: " + " | ".join(logs[-5:]))

    def cleanup(self, serial: str) -> None:
        for port in (VIDEO_PORT, CONTROL_PORT):
            self.run(["-s", serial, "forward", "--remove", f"tcp:{port}"], check=False)
