//! ADB orchestration — VENDOR-ONLY resolution (David's rule, port of
//! `linux/phase0/dexbench/adb.py`, itself a port of Swift `CoreADB`).
//!
//! adb is looked up ONLY in:
//!   1. `$DEXMONITOR_VENDOR_DIR/adb` if that variable is explicitly set
//!   2. `<project>/linux/vendor/adb`
//!   3. alongside the running executable (`<exe dir>/vendor/adb`,
//!      `<exe dir>/adb`) for the packaged app
//! Never in PATH, never a system copy. Missing -> hard error.

use std::fmt;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub const REMOTE_DEX: &str = "/data/local/tmp/dex-server.dex";
pub const VIDEO_PORT: u16 = 27190;
pub const CONTROL_PORT: u16 = 27191;
pub const SERVER_MAIN_CLASS: &str = "com.dexmonitor.server.Main";

#[derive(Debug)]
pub enum AdbError {
    NotFound(Vec<PathBuf>),
    DexNotFound(PathBuf),
    Failed(String),
    Io(std::io::Error),
}

impl fmt::Display for AdbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AdbError::NotFound(c) => write!(
                f,
                "adb vendorizado no encontrado (buscado en: {c:?}). \
                 Regla del proyecto: nunca se usa el adb del sistema."
            ),
            AdbError::DexNotFound(p) => write!(f, "dex-server.dex no encontrado en {}", p.display()),
            AdbError::Failed(m) => write!(f, "{m}"),
            AdbError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for AdbError {}

impl From<std::io::Error> for AdbError {
    fn from(e: std::io::Error) -> Self {
        AdbError::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, AdbError>;

fn is_executable_file(p: &PathBuf) -> bool {
    use std::os::unix::fs::PermissionsExt;
    p.is_file()
        && std::fs::metadata(p)
            .map(|m| m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
}

/// Project root for a source checkout: four levels above this crate's
/// manifest dir is not knowable at runtime, so resolution relies on the
/// env var or the executable location; `resolve_adb_in` is the pure core.
pub fn adb_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(dir) = std::env::var("DEXMONITOR_VENDOR_DIR") {
        if !dir.is_empty() {
            candidates.push(PathBuf::from(dir).join("adb"));
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("vendor").join("adb"));
            candidates.push(dir.join("adb"));
        }
    }
    candidates
}

pub fn resolve_adb() -> Result<PathBuf> {
    resolve_adb_in(&adb_candidates())
}

pub fn resolve_adb_in(candidates: &[PathBuf]) -> Result<PathBuf> {
    for c in candidates {
        if is_executable_file(c) {
            return Ok(c.clone());
        }
    }
    Err(AdbError::NotFound(candidates.to_vec()))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    pub serial: String,
    pub state: String,
    pub model: String,
}

impl Device {
    pub fn is_wireless(&self) -> bool {
        self.serial.contains(':') || self.serial.contains("_adb-tls-connect")
    }
}

/// Parse `adb devices -l` output (skips daemon chatter lines).
pub fn parse_devices(output: &str) -> Vec<Device> {
    let mut devs = Vec::new();
    for line in output.lines().skip(1) {
        if line.starts_with('*') {
            continue; // "* daemon started successfully" etc.
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 2 {
            continue;
        }
        let mut model = String::new();
        for tok in &parts[2..] {
            if let Some(m) = tok.strip_prefix("model:") {
                model = m.replace('_', " ");
            }
        }
        devs.push(Device {
            serial: parts[0].to_string(),
            state: parts[1].to_string(),
            model,
        });
    }
    devs
}

#[derive(Debug, Clone)]
pub struct LaunchConfig {
    pub width: u32,
    pub height: u32,
    pub dpi: u32,
    pub fps: u32,
    pub bitrate_mbps: u32,
    pub codec: &'static str, // "hevc" | "h264"
    pub audio: bool,
    pub screen_off: bool,
}

impl Default for LaunchConfig {
    fn default() -> Self {
        Self {
            width: 1920,
            height: 1080,
            dpi: 160,
            fps: 60,
            bitrate_mbps: 14,
            codec: "hevc",
            audio: true,
            screen_off: false,
        }
    }
}

pub struct Adb {
    pub path: PathBuf,
    pub dex_path: PathBuf,
}

impl Adb {
    pub fn new(dex_path: PathBuf) -> Result<Self> {
        Ok(Self { path: resolve_adb()?, dex_path })
    }

    pub fn with_adb_path(path: PathBuf, dex_path: PathBuf) -> Self {
        Self { path, dex_path }
    }

    pub fn run(&self, args: &[&str]) -> Result<String> {
        let out = Command::new(&self.path).args(args).output()?;
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        if !out.status.success() {
            return Err(AdbError::Failed(format!(
                "adb {} -> rc={}: {}",
                args.join(" "),
                out.status.code().unwrap_or(-1),
                text.trim()
            )));
        }
        Ok(text.trim().to_string())
    }

    pub fn run_unchecked(&self, args: &[&str]) -> String {
        match Command::new(&self.path).args(args).output() {
            Ok(out) => format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            )
            .trim()
            .to_string(),
            Err(e) => e.to_string(),
        }
    }

    pub fn version(&self) -> String {
        self.run_unchecked(&["version"])
            .lines()
            .next()
            .unwrap_or("")
            .to_string()
    }

    pub fn devices(&self) -> Vec<Device> {
        parse_devices(&self.run_unchecked(&["devices", "-l"]))
    }

    pub fn pair(&self, host: &str, port: u16, code: &str) -> Result<String> {
        let out = self.run(&["pair", &format!("{host}:{port}"), code])?;
        let lower = out.to_lowercase();
        if lower.contains("failed") || lower.contains("error") {
            return Err(AdbError::Failed(format!("adb pair falló: {out}")));
        }
        Ok(out)
    }

    pub fn connect(&self, host: &str, port: u16) -> Result<String> {
        let out = self.run_unchecked(&["connect", &format!("{host}:{port}")]);
        let lower = out.to_lowercase();
        if lower.contains("failed") || lower.contains("cannot") || lower.contains("unable") {
            return Err(AdbError::Failed(format!("adb connect falló: {out}")));
        }
        Ok(out)
    }

    /// Mirror of Swift `ADBManager.deployAndLaunchServer`: push dex,
    /// forward both ports, launch via app_process and wait for the
    /// `DEXMONITOR_READY` line. The returned Child owns the adb shell
    /// process that hosts the server.
    pub fn deploy_and_launch(
        &self,
        serial: &str,
        cfg: &LaunchConfig,
        ready_timeout: Duration,
    ) -> Result<Child> {
        if !self.dex_path.is_file() {
            return Err(AdbError::DexNotFound(self.dex_path.clone()));
        }
        let dex_str = self.dex_path.to_string_lossy().to_string();
        self.run(&["-s", serial, "push", &dex_str, REMOTE_DEX])?;
        for port in [VIDEO_PORT, CONTROL_PORT] {
            let p = format!("tcp:{port}");
            self.run(&["-s", serial, "forward", &p, &p])?;
        }
        let server_cmd = format!(
            "CLASSPATH={REMOTE_DEX} app_process / {SERVER_MAIN_CLASS} \
             --width={} --height={} --dpi={} --fps={} --bitrate={} --codec={} \
             --audio={} --screen-off={} --video-port={VIDEO_PORT} --control-port={CONTROL_PORT}",
            cfg.width,
            cfg.height,
            cfg.dpi,
            cfg.fps,
            cfg.bitrate_mbps,
            cfg.codec,
            cfg.audio,
            cfg.screen_off
        );
        let mut child = Command::new(&self.path)
            .args(["-s", serial, "shell", &server_cmd])
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()?;
        let stdout = child.stdout.take().expect("piped stdout");
        let deadline = Instant::now() + ready_timeout;
        let mut logs: Vec<String> = Vec::new();
        let mut reader = BufReader::new(stdout);
        // Note: blocking line read bounded by the deadline via the
        // server's own fast startup; on timeout we kill and report.
        loop {
            if Instant::now() > deadline {
                let _ = child.kill();
                return Err(AdbError::Failed(format!(
                    "El servidor no dijo DEXMONITOR_READY. Log: {}",
                    logs.iter().rev().take(5).cloned().collect::<Vec<_>>().join(" | ")
                )));
            }
            let mut line = String::new();
            match reader.read_line(&mut line) {
                Ok(0) => break, // EOF
                Ok(_) => {
                    let trimmed = line.trim_end().to_string();
                    let is_ready = trimmed.contains("DEXMONITOR_READY");
                    logs.push(trimmed);
                    if is_ready {
                        // Keep draining stdout so the pipe never blocks
                        // the server; hand ownership to a detached thread.
                        std::thread::spawn(move || {
                            let mut sink = String::new();
                            loop {
                                match reader.read_line(&mut sink) {
                                    Ok(0) | Err(_) => break,
                                    Ok(_) => sink.clear(),
                                }
                            }
                        });
                        return Ok(child);
                    }
                }
                Err(e) => return Err(AdbError::Io(e)),
            }
        }
        let _ = child.kill();
        Err(AdbError::Failed(format!(
            "El servidor terminó sin DEXMONITOR_READY. Log: {}",
            logs.iter().rev().take(5).cloned().collect::<Vec<_>>().join(" | ")
        )))
    }

    pub fn cleanup(&self, serial: &str) {
        for port in [VIDEO_PORT, CONTROL_PORT] {
            let p = format!("tcp:{port}");
            let _ = self.run_unchecked(&["-s", serial, "forward", "--remove", &p]);
        }
    }
}
