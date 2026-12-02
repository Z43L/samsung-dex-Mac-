//! DeXMonitor Linux — GTK4 app (Phase 3).
//!
//! Layout mirrors the macOS SwiftUI app: device discovery + profile
//! picker + HUD on the side, video viewport in the center. The heavy
//! lifting lives in the workspace crates:
//!   session (Wi-Fi-first state machine) · dex-media (decode/render)
//!   core-input (evdev→Android) · core-adb (vendor-only) ·
//!   core-discovery (own mDNS) · core-protocol (wire format)
//!
//! Threading: a worker thread owns the Session + decoder + renderer
//! and exchanges messages with the UI through shared queues; the UI
//! drains them on a 50 ms timer. Video frames are decoded to RGBA on
//! the worker and shown as GdkMemoryTextures (the zero-copy GLArea /
//! DMA-BUF viewport is the Phase-4 optimization).

use core_protocol::*;
use gtk4::gdk;
use gtk4::glib;
use gtk4::prelude::*;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// ---------- worker <-> UI messages ----------

enum UiUpdate {
    State(String),
    Hud { rtt: Option<f64>, battery: Option<u8>, fps: Option<f32>, bitrate: Option<u32> },
    Frame(gdk::MemoryTexture),
    Devices(Vec<String>),
    Log(String),
}

enum Cmd {
    Connect(usize), // profile index
    ConnectRelay { url: String, code: String, profile_idx: usize },
    Disconnect,
    Discover,
    Input(Vec<u8>),
    Control(Vec<u8>),
}

struct Queues {
    ui: Mutex<VecDeque<UiUpdate>>,
    cmd: Mutex<VecDeque<Cmd>>,
}

fn dex_path() -> PathBuf {
    if let Ok(p) = std::env::var("DEXMONITOR_DEX") {
        return PathBuf::from(p);
    }
    // Dev layout: <project>/android-server/build/dex-server.dex, found by
    // walking up from the executable and from the CWD.
    let mut starts: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        starts.push(exe);
    }
    if let Ok(cwd) = std::env::current_dir() {
        starts.push(cwd);
    }
    for start in starts {
        for a in start.ancestors() {
            let cand = a.join("android-server/build/dex-server.dex");
            if cand.is_file() {
                return cand;
            }
        }
    }
    PathBuf::from("android-server/build/dex-server.dex")
}

fn main() -> glib::ExitCode {
    // AppImage self-check (Phase 4 acceptance): prove the bundled adb
    // and dex resolve without any system adb, then exit before GTK.
    if std::env::args().any(|a| a == "--self-check") {
        match core_adb::Adb::new(dex_path()) {
            Ok(adb) => {
                println!("adb: {}", adb.path.display());
                println!("dex: {} (existe: {})", adb.dex_path.display(), adb.dex_path.is_file());
                let out = std::process::Command::new(adb.path)
                    .arg("version")
                    .output();
                match out {
                    Ok(o) => println!("adb version: {}", String::from_utf8_lossy(&o.stdout).lines().next().unwrap_or("")),
                    Err(e) => println!("adb no ejecutable: {e}"),
                }
                return glib::ExitCode::SUCCESS;
            }
            Err(e) => {
                println!("self-check FALLO: {e}");
                return glib::ExitCode::FAILURE;
            }
        }
    }

    let queues = Arc::new(Queues {
        ui: Mutex::new(VecDeque::new()),
        cmd: Mutex::new(VecDeque::new()),
    });

    let app = gtk4::Application::builder()
        .application_id("io.dexmonitor.linux")
        .build();

    let q = queues.clone();
    app.connect_activate(move |app| build_ui(app, q.clone()));
    app.run()
}

fn spawn_worker(queues: Arc<Queues>) {
    std::thread::spawn(move || worker_loop(queues));
}

fn worker_loop(queues: Arc<Queues>) {
    use dex_media::{AudioSink, MemorySink, Renderer, VideoDecoder};
    use session::relay::RelayConnector;
    use session::{Event, Session, WifiConnector};

    let push = |u: UiUpdate| queues.ui.lock().unwrap().push_back(u);

    /// La sesión activa, sea por Wi-Fi (ADB) o por relay (campus).
    enum AnySession {
        Wifi(Session<WifiConnector>),
        Relay(Session<RelayConnector>),
    }
    impl AnySession {
        fn tick(&mut self, now: Instant) {
            match self {
                AnySession::Wifi(s) => s.tick(now),
                AnySession::Relay(s) => s.tick(now),
            }
        }
        fn drain_events(&mut self) -> Vec<Event> {
            match self {
                AnySession::Wifi(s) => s.drain_events(),
                AnySession::Relay(s) => s.drain_events(),
            }
        }
        fn send_input(&mut self, payload: &[u8]) -> session::Result<()> {
            match self {
                AnySession::Wifi(s) => s.send_input(payload),
                AnySession::Relay(s) => s.send_input(payload),
            }
        }
        fn send_control(&mut self, payload: &[u8]) -> session::Result<()> {
            match self {
                AnySession::Wifi(s) => s.send_control(payload),
                AnySession::Relay(s) => s.send_control(payload),
            }
        }
        fn last_rtt_ms(&self) -> Option<f64> {
            match self {
                AnySession::Wifi(s) => s.last_rtt_ms,
                AnySession::Relay(s) => s.last_rtt_ms,
            }
        }
    }

    let mut sess: Option<AnySession> = None;
    let mut decoder: Option<VideoDecoder> = None;
    let mut renderer: Option<Renderer> = None;
    let mut audio = MemorySink::default(); // replaced by ALSA when available
    let mut alsa_tried = false;

    loop {
        // Commands from the UI.
        let cmds: Vec<Cmd> = queues.cmd.lock().unwrap().drain(..).collect();
        for cmd in cmds {
            match cmd {
                Cmd::Discover => {
                    push(UiUpdate::Log("Buscando por mDNS…".into()));
                    let mut names = Vec::new();
                    for _ in 0..3 {
                        if let Ok(found) = core_discovery::discover(
                            Duration::from_secs(4),
                            &[core_discovery::SERVICE_CONNECT],
                        ) {
                            for ep in &found {
                                names.push(format!(
                                    "{} — {}",
                                    ep.instance,
                                    ep.address().unwrap_or_else(|| "?".into())
                                ));
                            }
                            if !found.is_empty() {
                                break;
                            }
                        }
                    }
                    if names.is_empty() {
                        push(UiUpdate::Log("Sin respuesta mDNS (¿Depuración inalámbrica activa?)".into()));
                    }
                    push(UiUpdate::Devices(names));
                }
                Cmd::Connect(profile_idx) => {
                    match core_adb::Adb::new(dex_path()) {
                        Ok(adb) => {
                            let connector = WifiConnector {
                                adb,
                                discover_attempts: 3,
                                discover_timeout: Duration::from_secs(5),
                            };
                            let mut s = Session::new(connector, profile_idx);
                            s.start(Instant::now());
                            sess = Some(AnySession::Wifi(s));
                            decoder = VideoDecoder::new(true).ok();
                            renderer = Renderer::new_headless().ok();
                        }
                        Err(e) => push(UiUpdate::Log(format!("adb: {e}"))),
                    }
                }
                Cmd::ConnectRelay { url, code, profile_idx } => {
                    push(UiUpdate::Log(format!("Conectando por relay {url}…")));
                    let connector = RelayConnector { base_url: url, code };
                    let mut s = Session::new(connector, profile_idx);
                    s.start(Instant::now());
                    sess = Some(AnySession::Relay(s));
                    decoder = VideoDecoder::new(true).ok();
                    renderer = Renderer::new_headless().ok();
                }
                Cmd::Disconnect => {
                    sess = None;
                    push(UiUpdate::State("Desconectado".into()));
                }
                Cmd::Input(payload) => {
                    if let Some(s) = &mut sess {
                        let _ = s.send_input(&payload);
                    }
                }
                Cmd::Control(payload) => {
                    if let Some(s) = &mut sess {
                        let _ = s.send_control(&payload);
                    }
                }
            }
        }

        // Session tick + events.
        if let Some(s) = &mut sess {
            s.tick(Instant::now());
            for ev in s.drain_events() {
                match ev {
                    Event::StateChanged(st) => {
                        push(UiUpdate::State(format!("{st:?}")));
                    }
                    Event::Handshake(hs) => {
                        push(UiUpdate::Log(format!(
                            "Conectado a {} ({} {}×{})",
                            hs.device_name,
                            hs.codec_name(),
                            hs.width,
                            hs.height
                        )));
                    }
                    Event::Telemetry(t) => {
                        push(UiUpdate::Hud {
                            rtt: s.last_rtt_ms(),
                            battery: Some(t.battery),
                            fps: Some(t.fps),
                            bitrate: Some(t.bitrate_kbps),
                        });
                    }
                    Event::Rtt(rtt) => {
                        push(UiUpdate::Hud { rtt: Some(rtt), battery: None, fps: None, bitrate: None });
                    }
                    Event::VideoFrame(frame) => {
                        if !alsa_tried {
                            alsa_tried = true;
                        }
                        if let (Some(dec), Some(rend)) = (&mut decoder, &mut renderer) {
                            let is_hevc = frame.flags & FLAG_HEVC != 0;
                            if let Ok(frames) = dec.decode_annexb(&frame.payload, is_hevc, frame.timestamp_us) {
                                for f in frames {
                                    if let Some(nv12) = &f.nv12 {
                                        if let Ok(rgba) = rend.render_nv12(nv12, f.width, f.height) {
                                            let bytes = glib::Bytes::from_owned(rgba);
                                            let tex = gdk::MemoryTexture::new(
                                                f.width as i32,
                                                f.height as i32,
                                                gdk::MemoryFormat::R8g8b8a8,
                                                &bytes,
                                                (f.width * 4) as usize,
                                            );
                                            push(UiUpdate::Frame(tex));
                                        }
                                    }
                                }
                            }
                        }
                    }
                    Event::AudioFrame(frame) => {
                        audio.write_pcm(&frame.payload);
                    }
                    Event::ProfileChanged(idx) => {
                        push(UiUpdate::Log(format!("Perfil adaptativo → {}", PRESETS[idx].name)));
                    }
                    Event::ReconnectScheduled { attempt, delay } => {
                        push(UiUpdate::Log(format!(
                            "Reconectando (intento {attempt}) en {} s…",
                            delay.as_secs()
                        )));
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

// ---------- UI ----------

fn build_ui(app: &gtk4::Application, queues: Arc<Queues>) {
    spawn_worker(queues.clone());

    let window = gtk4::ApplicationWindow::builder()
        .application(app)
        .title("DeXMonitor — Linux")
        .default_width(1280)
        .default_height(800)
        .build();

    let header = gtk4::HeaderBar::new();
    let state_label = gtk4::Label::new(Some("Desconectado"));
    state_label.add_css_class("title");
    header.pack_end(&state_label);
    window.set_titlebar(Some(&header));

    let root = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);

    // Sidebar
    let side = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    side.set_width_request(300);
    side.set_margin_start(12);
    side.set_margin_end(12);
    side.set_margin_top(12);
    side.set_margin_bottom(12);

    let discover_btn = gtk4::Button::with_label("Buscar dispositivos Wi-Fi");
    let device_list = gtk4::ListBox::new();
    device_list.set_selection_mode(gtk4::SelectionMode::Single);

    let profile_drop = gtk4::DropDown::from_strings(
        &PRESETS.iter().map(|p| p.name).collect::<Vec<_>>(),
    );
    profile_drop.set_selected(0);

    let connect_btn = gtk4::Button::with_label("Conectar");
    connect_btn.add_css_class("suggested-action");
    let disconnect_btn = gtk4::Button::with_label("Desconectar");

    let relay_url = gtk4::Entry::new();
    relay_url.set_placeholder_text(Some("wss://tu-relay… (o ws://127.0.0.1:4430)"));
    if let Ok(u) = std::env::var("DEXMONITOR_RELAY_URL") {
        relay_url.set_text(&u);
    }
    let relay_code = gtk4::Entry::new();
    relay_code.set_placeholder_text(Some("Código de 6 dígitos del móvil"));
    relay_code.set_max_length(6);
    let relay_btn = gtk4::Button::with_label("Conectar por relay (campus)");
    {
        let q = queues.clone();
        let url_w = relay_url.clone();
        let code_w = relay_code.clone();
        let drop_w = profile_drop.clone();
        relay_btn.connect_clicked(move |_| {
            q.cmd.lock().unwrap().push_back(Cmd::ConnectRelay {
                url: url_w.text().to_string(),
                code: code_w.text().to_string(),
                profile_idx: drop_w.selected() as usize,
            });
        });
    }

    let hud = gtk4::Label::new(Some("RTT — · Batería — · FPS — · Bitrate —"));
    hud.set_wrap(true);
    hud.set_xalign(0.0);

    let nav_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    let back_btn = gtk4::Button::with_label("Atrás");
    let home_btn = gtk4::Button::with_label("Inicio");
    let recents_btn = gtk4::Button::with_label("Recientes");
    nav_row.append(&back_btn);
    nav_row.append(&home_btn);
    nav_row.append(&recents_btn);

    let log_view = gtk4::Label::new(None);
    log_view.set_wrap(true);
    log_view.set_xalign(0.0);
    log_view.add_css_class("dim-label");

    side.append(&discover_btn);
    side.append(&device_list);
    side.append(&gtk4::Label::new(Some("Perfil de pantalla")));
    side.append(&profile_drop);
    side.append(&connect_btn);
    side.append(&disconnect_btn);
    side.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));
    side.append(&gtk4::Label::new(Some("Relay (red capada / campus)")));
    side.append(&relay_url);
    side.append(&relay_code);
    side.append(&relay_btn);
    side.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));
    side.append(&hud);
    side.append(&nav_row);
    side.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));
    side.append(&log_view);

    // Viewport
    let picture = gtk4::Picture::new();
    picture.set_hexpand(true);
    picture.set_vexpand(true);
    picture.set_can_shrink(true);
    picture.set_focusable(true);

    root.append(&side);
    root.append(&gtk4::Separator::new(gtk4::Orientation::Vertical));
    root.append(&picture);
    window.set_child(Some(&root));

    // --- wiring ---
    let q = queues.clone();
    discover_btn.connect_clicked(move |_| {
        q.cmd.lock().unwrap().push_back(Cmd::Discover);
    });
    let q = queues.clone();
    let drop_ref = profile_drop.clone();
    connect_btn.connect_clicked(move |_| {
        let idx = drop_ref.selected() as usize;
        q.cmd.lock().unwrap().push_back(Cmd::Connect(idx.min(PRESETS.len() - 1)));
    });
    let q = queues.clone();
    disconnect_btn.connect_clicked(move |_| {
        q.cmd.lock().unwrap().push_back(Cmd::Disconnect);
    });
    for (btn, cmd) in [
        (&back_btn, CMD_NAV_BACK),
        (&home_btn, CMD_NAV_HOME),
        (&recents_btn, CMD_NAV_RECENTS),
    ] {
        let q = queues.clone();
        btn.connect_clicked(move |_| {
            q.cmd.lock().unwrap().push_back(Cmd::Control(encode_command(cmd)));
        });
    }

    // Keyboard input on the viewport (evdev hardware codes → Android).
    let key_ctl = gtk4::EventControllerKey::new();
    let q = queues.clone();
    let modifiers = Rc::new(RefCell::new(core_input::Modifiers::default()));
    let mods = modifiers.clone();
    key_ctl.connect_key_pressed(move |_, _keyval, hw_code, _state| {
        let mut m = mods.borrow_mut();
        match hw_code {
            50 | 62 => m.shift = true,     // evdev L/R shift (hw = evdev+8)
            37 | 105 => m.ctrl = true,
            64 | 108 => m.alt = true,
            133 | 134 => m.meta_ = true,
            _ => {}
        }
        if let Some(android) = core_input::map_gtk_hardware_code(hw_code) {
            let meta = core_input::map_modifiers(&m, true);
            let ev = KeyboardEvent { action: 0, android_keycode: android, meta_state: meta, repeat: 0 };
            q.cmd.lock().unwrap().push_back(Cmd::Input(ev.encode_payload()));
        }
        glib::Propagation::Proceed
    });
    let mods = modifiers.clone();
    let q = queues.clone();
    key_ctl.connect_key_released(move |_, _keyval, hw_code, _state| {
        let mut m = mods.borrow_mut();
        match hw_code {
            50 | 62 => m.shift = false,
            37 | 105 => m.ctrl = false,
            64 | 108 => m.alt = false,
            133 | 134 => m.meta_ = false,
            _ => {}
        }
        if let Some(android) = core_input::map_gtk_hardware_code(hw_code) {
            let meta = core_input::map_modifiers(&m, true);
            let ev = KeyboardEvent { action: 1, android_keycode: android, meta_state: meta, repeat: 0 };
            q.cmd.lock().unwrap().push_back(Cmd::Input(ev.encode_payload()));
        }
    });
    picture.add_controller(key_ctl);

    // Mouse input: click + drag on the viewport, normalized coords.
    let click = gtk4::GestureClick::new();
    click.set_button(0);
    let pic = picture.clone();
    let q = queues.clone();
    click.connect_pressed(move |_, _, x, y| {
        let (nx, ny) = normalize(&pic, x, y);
        let ev = MouseEvent { action: 1, buttons: 1, x: nx, y: ny, scroll_x: 0.0, scroll_y: 0.0 };
        q.cmd.lock().unwrap().push_back(Cmd::Input(ev.encode_payload()));
        pic.grab_focus();
    });
    let pic = picture.clone();
    let q = queues.clone();
    click.connect_released(move |_, _, x, y| {
        let (nx, ny) = normalize(&pic, x, y);
        let ev = MouseEvent { action: 2, buttons: 0, x: nx, y: ny, scroll_x: 0.0, scroll_y: 0.0 };
        q.cmd.lock().unwrap().push_back(Cmd::Input(ev.encode_payload()));
    });
    picture.add_controller(click);

    let motion = gtk4::EventControllerMotion::new();
    let pic = picture.clone();
    let q = queues.clone();
    motion.connect_motion(move |_, x, y| {
        let (nx, ny) = normalize(&pic, x, y);
        let ev = MouseEvent { action: 0, buttons: 0, x: nx, y: ny, scroll_x: 0.0, scroll_y: 0.0 };
        q.cmd.lock().unwrap().push_back(Cmd::Input(ev.encode_payload()));
    });
    picture.add_controller(motion);

    // Scroll wheel.
    let scroll = gtk4::EventControllerScroll::new(gtk4::EventControllerScrollFlags::VERTICAL);
    let q = queues.clone();
    scroll.connect_scroll(move |_, _, dy| {
        let ev = MouseEvent { action: 3, buttons: 0, x: 0.5, y: 0.5, scroll_x: 0.0, scroll_y: -dy as f32 };
        q.cmd.lock().unwrap().push_back(Cmd::Input(ev.encode_payload()));
        glib::Propagation::Stop
    });
    picture.add_controller(scroll);

    // UI update pump (50 ms).
    let state_label2 = state_label.clone();
    let hud2 = hud.clone();
    let log2 = log_view.clone();
    let pic2 = picture.clone();
    let list2 = device_list.clone();
    glib::timeout_add_local(Duration::from_millis(50), move || {
        let updates: Vec<UiUpdate> = queues.ui.lock().unwrap().drain(..).collect();
        for u in updates {
            match u {
                UiUpdate::State(s) => state_label2.set_text(&s),
                UiUpdate::Hud { rtt, battery, fps, bitrate } => {
                    hud2.set_text(&format!(
                        "RTT {} · Batería {} · FPS {} · Bitrate {}",
                        rtt.map(|v| format!("{v:.0} ms")).unwrap_or_else(|| "—".into()),
                        battery.map(|v| format!("{v}%")).unwrap_or_else(|| "—".into()),
                        fps.map(|v| format!("{v:.0}")).unwrap_or_else(|| "—".into()),
                        bitrate.map(|v| format!("{v} kbps")).unwrap_or_else(|| "—".into()),
                    ));
                }
                UiUpdate::Frame(tex) => pic2.set_paintable(Some(&tex)),
                UiUpdate::Devices(names) => {
                    while let Some(child) = list2.first_child() {
                        list2.remove(&child);
                    }
                    for n in names {
                        list2.append(&gtk4::Label::new(Some(&n)));
                    }
                }
                UiUpdate::Log(msg) => {
                    let prev = log2.text();
                    let mut lines: Vec<&str> = prev.split('\n').filter(|l| !l.is_empty()).collect();
                    lines.push(&msg);
                    if lines.len() > 6 {
                        lines.drain(..lines.len() - 6);
                    }
                    log2.set_text(&lines.join("\n"));
                }
            }
        }
        glib::ControlFlow::Continue
    });

    window.present();
}

fn normalize(pic: &gtk4::Picture, x: f64, y: f64) -> (f32, f32) {
    let w = pic.width().max(1) as f64;
    let h = pic.height().max(1) as f64;
    ((x / w).clamp(0.0, 1.0) as f32, (y / h).clamp(0.0, 1.0) as f32)
}
