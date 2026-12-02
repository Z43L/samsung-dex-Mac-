# Fase 0 — Banco de pruebas Wi-Fi (Python, stdlib + adb vendorizado)

Valida el protocolo y el camino Wi-Fi de DeXMonitor **sin escribir aún la app Linux**.
Reglas aplicadas: cero herramientas externas (nada de scrcpy/ffmpeg/Avahi) y adb
SOLO desde `../vendor/` — si no está, error duro; nunca se mira el del sistema.

## Piezas

| Fichero | Qué es |
|---|---|
| `dexbench/protocol.py` | Protocolo binario v1 portado de Packet/Messages.swift + Protocol.java: frames, handshake, telemetría, clipboard, comandos, ratón/teclado |
| `dexbench/mdns.py` | Cliente DNS-SD/mDNS **propio** (query PTR + parseo SRV/A/TXT con compresión DNS) para `_adb-tls-connect` y `_adb-tls-pairing` |
| `dexbench/adb.py` | Orquestación ADB vendorizada: devices/pair/connect/push/forward y despliegue del servidor (réplica de ADBManager.swift) |
| `dexbench/session.py` | Cliente de sesión: vídeo primero, control después; handshake, telemetría, ping/pong con RTT, captura Annex-B a fichero |
| `dexbench/fake_server.py` | Servidor Android falso en Python (imita Main.java) para probar todo sin teléfono |
| `bench.py` | CLI: `doctor`, `discover`, `devices`, `pair`, `connect`, `session`, `fake-session` |
| `tests/test_phase0.py` | 5 tests: roundtrip de frames con trozos arbitrarios, magic/payload inválidos, telemetría/clipboard/input, parseo mDNS con compresión, forma de la query |

## Resultados (2026-12-02, en la VM de Muse)

- ✅ `python3 -m unittest discover -s tests` → **5/5 OK**
  (el test mDNS destapó y corrigió un bug real: el formato de cabecera de registro DNS es `>HHIH`, no `>HIHI`)
- ✅ `bench.py doctor` → adb vendorizado v37.0.3 y dex-server.dex (33.488 B) detectados; adb del sistema: ninguno, ignorado por regla
- ✅ `bench.py fake-session` → **E2E PASS**: handshake HEVC 1920×1080, 30 fps de frames
  (config + keyframe + deltas), telemetría cada 1 s, ping/pong con RTT ~0,2 ms, captura .h265 escrita
- ⚠️ `bench.py devices` → sin dispositivos (esperado aquí)
- ⚠️ `bench.py discover` → en esta VM el sandbox bloquea el multicast (`PermissionError`,
  ya degradado a mensaje limpio). **Pero sí probado en red real**: el módulo mDNS se
  ejecutó en el Mac de David (su LAN) el 2026-12-02 → funcionó y encontró **0**
  dispositivos: la Depuración inalámbrica del Galaxy está apagada ahora mismo.
  Esa prueba destapó otro bug real: en macOS el puerto 5353 lo ocupa mDNSResponder
  y hay que abrir el socket con `SO_REUSEPORT` (corregido; en Linux protege igual
  frente a Avahi).

## ✅ PRUEBA REAL SUPERADA (2026-12-02, desde el Mac por SSH, Galaxy S23 Ultra de David)

Cadena completa por Wi-Fi, sin pairing nuevo (la clave ADB del Mac ya estaba autorizada):

1. **Descubrimiento mDNS propio** → `10.64.234.47:42345` (SM-S918B, TXT name=SM-S918B).
   Hallazgo: el responder de Android es intermitente — 2 de cada 3 intentos de 10 s
   lo encuentran. La app debe reintentar el *descubrimiento completo*, no martillear
   queries dentro de un intento (el re-preguntar cada 1,5 s empeoraba los resultados).
2. **adb connect + despliegue** del `dex-server.dex` con el adb del proyecto → `DEXMONITOR_READY`.
3. **Sesión real 12 s**: handshake `samsung SM-S918B`, display virtual con **DeX real**
   (en `dumpsys activity`: `com.honeyspace.dexservice.SecondaryLauncher` como HOME del display).
4. **Vídeo: 669 frames, 21,8 MB capturados** — verificado con ffprobe: **HEVC 1920×1080, 668 frames decodificables**.
   Telemetría: **59,8 fps @ 14.813 kbps**. Audio: 1.125 frames PCM. Ping/pong: **RTT 10,4 ms** por Wi-Fi.

### 🐛 Bug/diagnóstico clave de la prueba real: display virtual en OFF si el móvil duerme
Las primeras sesiones daban **0 frames de vídeo** con todo lo demás OK (handshake,
audio, telemetría con fps=0). Causa raíz en `dumpsys display`: el display virtual
nacía con **`state OFF`** porque el teléfono estaba en *Dozing* (pantalla apagada/
bloqueado) — SurfaceFlinger no compone y el encoder no recibe ni el frame de config.
Con el teléfono despierto (`KEYCODE_WAKEUP` + `svc power stayon`), vídeo perfecto.
**Corrección que debe llevar el port (servidor Android)**: encender explícitamente
su display virtual al crearlo (power mode NORMAL sobre el token del display virtual)
y/o mantener el dispositivo despierto durante la sesión — no depender de que el
usuario tenga el móvil despierto. En la app Mac este fallo pasaba inadvertido
porque al usarla el móvil solía estar despierto.

### ✅ CORREGIDO en el servidor (2026-12-02, mismo día)
Sonda reflexiva en el propio dispositivo localizó la API exacta:
`IDisplayManager.requestDisplayPower(displayId, state)` → `true` como shell.
Implementación: nueva clase `display/DisplayPower.java` +
`VirtualDisplayController.ensureDisplayOn()` (al crear el display y watchdog
cada 2 s desde el hilo de telemetría de `Main`). Verificación con el móvil
**dormido a propósito** (KEYCODE_SLEEP, sin wakeup manual): el log muestra
`state=0 → requestDisplayPower(31, STATE_ON) -> true`, el watchdog repite ante
un `state=1` posterior, y la sesión entrega **559 frames HEVC, telemetría
60,3 fps**, RTT 10,6 ms. El dex corregido (36 KB) está commiteado en
`android-server/build/dex-server.dex`.

## Prueba real (repetible, en tu red)

En un Linux (o con este mismo Python en el Mac) conectado a la misma Wi-Fi que el Galaxy:

```bash
cd linux/phase0
python3 bench.py doctor
# En el Galaxy: Ajustes → Opciones de desarrollador → Depuración inalámbrica (ON)
python3 bench.py discover                      # debe listar el servicio _adb-tls-connect
python3 bench.py pair <ip> <puerto-pairing> <codigo-6-digitos>   # solo la primera vez
python3 bench.py discover                      # ahora con host:puerto de conexión
python3 bench.py connect <ip> <puerto-connect>
python3 bench.py devices                       # debe salir el Galaxy como Wi-Fi
python3 bench.py session <serial-wifi> --seconds 15 --capture captura.h265
```

Criterio de aceptación de la Fase 0: `session` imprime handshake con el nombre real
del dispositivo, >100 frames de vídeo con ≥1 config y ≥1 keyframe, telemetría viva
y pongs respondidos — todo por Wi-Fi, sin cable tras el pairing.
