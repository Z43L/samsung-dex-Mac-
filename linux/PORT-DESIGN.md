# DeXMonitor para Linux — Diseño del port v1

Fecha: 2026-12-02 · Base: código macOS traído a `~/workspace/dex-linux/DeXMonitor/`
(34 ficheros fuente, 5.003 LOC Swift+Java, `dex-server.dex` precompilado incluido).

## 0. Principios (reglas de David, no negociables)

1. **Mínimas herramientas externas.** Nada de scrcpy, ffmpeg CLI, OBS ni wrappers.
   Solo se permiten: (a) código propio, (b) el `adb` vendorizado, (c) librerías
   del SO enlazadas como librería (equivalente a usar VideoToolbox/Metal en Mac).
2. **Si está en el proyecto, se usa el del proyecto — nunca el del sistema.**
   Resolución de dependencias SOLO desde el bundle/vendor, con error claro si
   falta. Sin fallback a PATH/Homebrew/apt. Las crates de Rust se vendorizan
   (`cargo vendor` → `vendor/crates/`) y el build es offline.
3. **Wi-Fi primero.** La conexión principal es inalámbrica; el cable es solo
   bootstrap opcional. La sesión debe sobrevivir a cortes de Wi-Fi.

## 1. Qué se reutiliza TAL CUAL (sin tocar)

| Pieza | Motivo |
|---|---|
| `android-server/` completo (Java) | Corre en el teléfono; es agnóstico al SO del host |
| `android-server/build/dex-server.dex` (33 KB) | Precompilado y commiteado: el usuario Linux no necesita JDK ni Android SDK |
| `docs/protocol.md` — protocolo binario v1 | Contrato host↔teléfono: cabecera 16 B, canales 0x01–0x04, handshake/telemetría/clipboard/comandos, eventos de ratón/teclado |
| Perfiles de pantalla | Mismos presets, cambiando el default: en Linux se detecta el monitor real en vez de «MacBook 16:10» |
| Tabla de mapeo de teclas | Los datos (tecla→Android keycode) se reutilizan; cambia la fuente: evdev/XKB en vez de Carbon |
| Casos de `DeXMonitorSelfTest` | Se portan como tests del CoreProtocol en Rust |

## 2. Mapa de módulos: macOS → Linux

| Módulo Mac (Swift) | Equivalente Linux (Rust) | Trabajo |
|---|---|---|
| CoreProtocol (Packet, Messages, DisplayProfile) | `core-protocol` | Traducción 1:1. Foundation→std. Sin dependencias externas |
| CoreProtocol/StreamClient (NWConnection) | `core-protocol` con `std::net::TcpStream` | TCP_NODELAY + keepalive vía socket options. Mismos puertos loopback 27190/27191 tras `adb forward` |
| CoreADB (Process → adb) | `core-adb` | Igual, pero resuelve SOLO `vendor/adb` (ver §3). Parsea `devices -l`, pair/connect/push/forward igual |
| CoreDiscovery (NWBrowser Bonjour) | `core-discovery` — **mDNS propio** | Cliente DNS-SD implementado en casa (~200 líneas, UDP multicast 224.0.0.251:5353): query/parse de `_adb-tls-connect._tcp` y `_adb-tls-pairing._tcp`. NO se usa Avahi (servicio del sistema) ni crates de mDNS |
| DeXMedia/VideoDecoder (VideoToolbox) | `dex-media` — libavcodec + VA-API | Decode HEVC/H.264 por hardware (fallback software). Librería enlazada, no herramienta externa |
| DeXMedia/MetalVideoRenderer (CVMetalTextureCache) | `dex-media` — EGL/OpenGL + DMA-BUF | Zero-copy: del buffer VA-API a textura GL por DMA-BUF (el equivalente Linux de CVMetalTextureCache) |
| DeXMedia/AnnexBParser | `dex-media` | Traducción 1:1 (es lógica pura) |
| DeXMedia/AudioPlayer (AVAudioEngine) | `dex-media` — PipeWire (fallback ALSA) | PCM 48 kHz estéreo tal cual sale del protocolo |
| CoreInput/KeyCodeMapper (Carbon) | `core-input` — evdev keycodes + XKB | Misma tabla destino (Android), nueva tabla origen |
| DeXMonitorApp/SessionController | `app` — máquina de estados | Se porta la lógica y se AÑADE reconexión (§4) |
| DeXMonitorApp/ContentView + viewport (SwiftUI/MetalKit) | `app` — GTK4 | Ventana, lista de dispositivos, HUD y viewport GL. GTK es librería del SO, como AppKit en Mac |
| QR de emparejamiento (CoreImage) | `app` — generador QR vendorizado | Payload idéntico: `WIFI:T:ADB;S:<name>;P:<pass>;;` |

## 3. Dependencias y vendor/ (aplicación directa de la regla 2)

```
linux/vendor/
├── adb               # platform-tools Linux x86_64, v37.0.3 — YA VENDORIZADO
├── adb.sha256        # 7c8042370cb04ad0f6ead179174d8cc52f119ffbcafdefe6db9a4db49b731f95
├── NOTICE-adb.txt    # licencia/notas de Google
└── crates/           # (fase 1) cargo vendor: build 100% offline
```

- `core-adb` busca adb en: (1) junto al ejecutable, (2) `vendor/` del proyecto.
  **Nada más.** Si no está → error «adb vendorizado no encontrado», jamás el del sistema.
- El `adb` de Mac que traía la .app (Mach-O) no sirve en Linux; se sustituye por
  el de Linux en el mismo concepto de bundle. Pendiente: binario arm64 cuando
  haya host Linux ARM que probar.
- Build del servidor Android: sigue necesitando JDK+SDK, pero SOLO para quien
  modifique el servidor Java. Para compilar/ejecutar el cliente Linux: Rust +
  librerías del sistema de desarrollo (GTK4, libavcodec, libva) — son el
  equivalente a Xcode/frameworks en Mac, no herramientas de runtime.

## 4. Diseño Wi-Fi-first (el corazón del port)

Estado actual en Mac: descubrimiento mDNS + pairing (código/QR) + `adb connect`
+ ping/pong cada 2 s. Todo el tráfico va tunelizado por Wireless ADB (TLS)
→ `adb forward` → loopback 27190/27191. Se MANTIENE ese transporte (cifrado,
sin puertos abiertos en la LAN, cero configuración de red).

Lo que se añade respecto a la versión Mac:

1. **Reconexión automática** (no existe en Mac: un corte desmonta la sesión):
   máquina de estados `Connected → Degraded (RTT>p95 o pong perdido) →
   Reconnecting (backoff 1/2/4/8/15 s: redescubrir por mDNS → adb connect →
   re-forward → re-handshake → pedir IDR keyframe)` → la ventana nunca se cierra sola.
2. **Bitrate adaptativo**: si el RTT medido por ping/pong supera ~80 ms
   sostenido, bajar un escalón de perfil (p. ej. QHD 22 Mbps → FHD 14 Mbps)
   y avisar en el HUD; recuperar al mejorar. HEVC primero, siempre.
3. **Redescubrimiento continuo**: el puerto de Wireless ADB cambia en cada
   activación; el cliente mDNS escucha siempre en segundo plano y actualiza
   el endpoint sin intervención (la versión Mac ya resuelve, falta el re-enganche).
4. **`tcpip 5555` degradado a solo-bootstrap**: botón «activar Wi-Fi desde USB»
   con aviso de que es el modo legacy sin TLS; la sesión permanente usa
   siempre el pairing TLS de Depuración inalámbrica.
5. **Sin USB para permisos**: por Wi-Fi no hace falta regla udev; la regla
   `51-android.rules` solo se ofrece si el usuario usa el bootstrap por cable.

## 5. Stack decidido (y alternativas descartadas)

**Rust (un solo binario) + GTK4 + libavcodec/VA-API + EGL.**
- A favor: binario único empaquetable en AppImage con vendor/ dentro; control
  total de sockets/mDNS sin crates obligatorios; rendimiento para decode+render.
- Descartado Swift en Linux: CoreProtocol/CoreADB portarían bien, pero no hay
  SwiftUI, ni Network.framework, ni VideoToolbox/Metal — la mitad visual/media
  habría que reescribirla igual contra C, sin ecosistema.
- Descartado Tauri/Electron: el webview sale del sistema (dependencia oculta
  contraria a la regla 2) y el camino de vídeo zero-copy se complica.
- Descartado Python para la app final: se usa SOLO como banco de pruebas de
  la Fase 0 (validar protocolo y Wi-Fi contra el teléfono real en días, no semanas).

## 6. Fases y criterios de aceptación

- **Fase 0 — Banco de pruebas (Python, stdlib + vendor/adb)**: pairing TLS por
  mDNS propio, despliegue del dex, forward, handshake y captura de telemetría
  y de los primeros NALUs HEVC a fichero. Aceptación: sesión contra el Galaxy
  real por Wi-Fi, sin cable tras el pairing, y fichero .h265 reproducible.
- **Fase 1 — Core en Rust** ✅ HECHA (2026-12-02): core-protocol + core-adb +
  core-discovery en `linux/client/`, única crate externa `libc` vendorizada en
  `vendor/crates/`. Aceptación cumplida: `cargo test --offline` = **14/14 en verde**
  (SelfTest Swift 1–6 portados; 7 Annex-B → Fase 2, 8 KeyCodeMapper → core-input).
- **Fase 2 — Media** ✅ HECHA (2026-12-02, ver `linux/client/README.md`): crate
  `dex-media` — Annex-B (SelfTest 7), decoder libavcodec con intento VA-API y
  fallback software, renderer EGL/GLES2 NV12→RGB por shader, audio ALSA.
  Verificado: captura real de la Fase 0 decodificada entera (668 frames =
  conteo ffprobe) y renderizada por EGL. Pendiente de hardware real (la VM no
  tiene GPU): VA-API/DMA-BUF zero-copy y la aceptación visual 60 fps, que se
  cierra en la Fase 3.
- **Fase 3 — App GTK4 + Wi-Fi-first** ✅ HECHA (2026-12-02, ver
  `linux/client/README.md`): UI GTK4, perfiles, HUD (RTT/batería/FPS),
  `core-input` evdev (SelfTest 8) y crate `session` con reconexión automática
  (backoff + re-descubrimiento mDNS) y bitrate adaptativo por RTT, probados
  headless (30/30 tests del workspace, smoke test de UI por Broadway).
  Pendiente en hardware real: la aceptación «apagar/encender el Wi-Fi a mitad
  de sesión y que se recupere sola» de punta a punta.
- **Fase 4 — Empaquetado** ✅ HECHA (2026-12-02): `linux/build-appimage.sh`
  genera `DeXMonitor-x86_64.AppImage` (62 MB) con binario, librerías, adb
  vendorizado, dex y esquemas GTK. Aceptación de la regla 2 SUPERADA: en un
  entorno vacío (`env -i`, esta VM no tiene adb del sistema) el self-check
  del AppImage resuelve el adb DENTRO del paquete y lo ejecuta (1.0.41);
  la UI arranca desde el AppImage por Broadway headless.

- **Fase 5 — Modo Relay** (en curso, diseño en `linux/RELAY-DESIGN.md`): la
  máquina objetivo pasa a ser un Linux del campus de 42 con la red capada
  (sin LAN compartida con el móvil, sin mDNS, sin puertos entrantes) → ADB
  por red imposible. Solución: relay saliente WSS/443 con emparejamiento por
  código (patrón TeamViewer/AnyDesk); el protocolo v1 viaja intacto dentro
  del túnel y la crate `session` lo reutiliza vía un `RelayConnector`.
  **5a ✅ HECHA (2026-12-02)**: crate `relay` — núcleo de emparejamiento por
  código + tubo de bytes, 3 tests de integración (un frame v1 real cruza el
  relay byte a byte).
  **5b ✅ HECHA (2026-12-02)**: transporte WebSocket en el relay
  (`dexmonitor-relay --ws`, pensado para vivir tras un túnel que termina
  el TLS), `RelayConnector` + `WsLink` en la crate `session` (wss con
  rustls + raíces webpki, proxy HTTPS vía CONNECT respetando NO_PROXY,
  mismo handshake/keyframe/reconexión que el camino Wi-Fi) y sección
  Relay en la app (URL + código de 6 dígitos, variable
  `DEXMONITOR_RELAY_URL`). Test de sesión completa a través de un relay
  WS real con teléfono simulado: handshake, vídeo y ping/pong cruzan.
  **Sin VPS (decisión suya)**: el relay corre en el Mac de casa tras un
  túnel gratuito de Cloudflare (o Tailscale Funnel) —
  `linux/relay-hosting/`. Sigue: 5c modo saliente en el servidor
  Android + cifrado E2E.

- **Objetivo campus 42 — glibc 2.35 ✅ (2026-12-02)**: la máquina del
  campus es Ubuntu 22.04 (glibc 2.35 — no existe glibc 3.5 —, GTK 4.6,
  FFmpeg 4.4). La app se compila con `cargo-zigbuild` contra glibc
  2.35 usando un devroot jammy (`~/.local/devroot-jammy`: GTK 4.6.9,
  libavcodec 58) y la feature del crate gtk4 baja a `v4_6` (sin
  `set_content_fit`, 4.8+). Verificado: el binario pide como máximo
  GLIBC_2.34; self-check y UI (Xvfb) corren en un entorno jammy puro
  (su propio ld.so 2.35); `build-appimage.sh` empaqueta las librerías
  jammy y FALLA si algo del paquete requiere GLIBC > 2.35. AppImage
  resultante: 54 MB.

Dispositivos de prueba: Galaxy S23 Ultra de David (el suyo real) y el S24 Ultra
para el que se diseñó la app Mac.

## 7. Riesgos abiertos

- VA-API/HEVC no está en todo el hardware Linux (fallback software previsto; en FHD es viable).
- Wayland: captura de ratón relativo, atajos globales y portapapeles tienen restricciones frente a X11 — prototipar en Wayland desde la Fase 2, no al final.
- Wireless ADB se desactiva solo en algunos One UI tras reinicio/inactividad: la app debe guiar el re-pairing, no fallar en silencio.
- El servidor Java usa APIs internas de Android (reflexión en ShellContext/InputInjector): un cambio de One UI puede romperlo — mantener los tests contra dispositivo real por versión.
