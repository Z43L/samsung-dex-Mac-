# Cliente Linux en Rust — Fase 1 (core)

Workspace Cargo con **cero crates de terceros salvo `libc`** (solo para 3
setsockopt de mDNS), vendorizada en `../vendor/crates/`: el build es
100% offline (`cargo test --offline`), cumpliendo la regla del proyecto.

| Crate | Puerto de | Estado |
|---|---|---|
| `core-protocol` | Swift CoreProtocol (Packet/Messages/DisplayProfile) | ✅ tests = SelfTest Swift 1–6 |
| `core-discovery` | mDNS propio del banco Python (validado en vivo) | ✅ tests de wire format |
| `core-adb` | Swift CoreADB / bench adb.py, resolución SOLO vendor | ✅ tests de parseo y resolución |

Build: `cargo test --offline` → 14 tests en verde.
Pendiente: SelfTest 7 (Annex-B → crate media, Fase 2) y 8 (KeyCodeMapper
evdev/XKB → core-input, Fase 3).

## Fase 2 — dex-media ✅ (2026-12-02)

| Pieza | Estado |
|---|---|
| `annexb` | Puerto 1:1 del Swift; SelfTest 7 en verde |
| `decoder` | libavcodec por FFI + shim C de 20 líneas; intenta VA-API (`/dev/dri/renderD128`) y cae a software sin error. Formatos de píxel resueltos por nombre en runtime (los enums cambian entre majors de FFmpeg) |
| `renderer` | EGL/GLES2, conversión NV12→RGB por shader, headless (surfaceless) o sobre ventana en Fase 3. Path DMA-BUF zero-copy previsto sobre frames VA-API |
| `audio` | ALSA 48 kHz S16 estéreo (en distros modernas ALSA enruta a PipeWire) + sink en memoria para tests |

Verificación real: la captura HEVC de la Fase 0 (Galaxy S23 Ultra por
Wi-Fi) se decodifica entera: **668 frames 1920×1080 — el mismo conteo
que ffprobe** — y el primer frame se renderiza por EGL con contenido
real (no negro). Total workspace: **20/20 tests**.

No verificable en esta VM (sin `/dev/dri` ni GPU): VA-API y DMA-BUF
zero-copy; el código está y degrada a software. La aceptación visual
«60 fps en pantalla» se cierra en la Fase 3 sobre hardware real.

Entorno de esta VM: FFmpeg 8 en runtime sin `-dev` de su versión en
apt → headers/libs extraídos de .deb a `~/workspace/.local/devroot`;
compilar con `DEX_DEVROOT=$HOME/workspace/.local/devroot` y ejecutar
tests con `LD_LIBRARY_PATH=$DEX_DEVROOT/usr/lib/x86_64-linux-gnu` y
`__EGL_VENDOR_LIBRARY_DIRS=$DEX_DEVROOT/usr/share/glvnd/egl_vendor.d`.
En una máquina de desarrollo normal (con los `-dev` del sistema) no
hace falta nada de esto.

## Fase 3 — app GTK4 + Wi-Fi-first ✅ (2026-12-02)

| Pieza | Estado |
|---|---|
| `core-input` | Tabla evdev→Android 1:1 con la Swift (mismos destinos), Super hace de Command (→Ctrl por defecto). SelfTest 8 adaptado en verde |
| `session` | **Lo que la app de Mac no tiene**: máquina de estados con reconexión automática (backoff 1/2/4/8/15 s, re-descubrimiento mDNS porque el puerto cambia, re-handshake, petición de keyframe) y bitrate adaptativo por RTT (degrada a los 3 pongs >80 ms, se recupera tras 30 s buenos). 7 tests headless con reloj inyectado |
| `app` (binario `dexmonitor`) | GTK4: sidebar con descubrimiento, perfiles, HUD (RTT/batería/FPS/bitrate), botones de navegación; viewport con frames decodificados; teclado/ratón/rueda → input del protocolo. Worker thread + colas, UI a 50 ms |

Verificación: workspace **30/30 tests**; binario release 1,0 MB;
smoke test real de la UI por Broadway headless (la app arranca y sirve
su ventana sin display). Pendiente de hardware real: sesión completa
desde la app contra el Galaxy (la cadena ya está probada por piezas:
Fases 0–2 + `WifiConnector` usa exactamente ese camino) y el viewport
zero-copy GLArea/DMA-BUF (hoy: texturas en memoria), que es Fase 4.

Para compilar la app en esta VM hace falta además
`PKG_CONFIG_PATH=$DEX_DEVROOT/usr/lib/x86_64-linux-gnu/pkgconfig`
(GTK4 extraído de .deb al devroot, con `prefix` reescrito y un stub
`vulkan.pc`; en una máquina normal basta `libgtk-4-dev`).
