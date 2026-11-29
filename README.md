# DeXMonitor — Samsung DeX Wireless para macOS

Aplicación nativa de macOS (**Swift 6 + SwiftUI + Metal + VideoToolbox**) con motor de streaming binario propio y servidor Android dedicado (`dex-server.dex`) diseñada para ejecutar **Samsung DeX** desde un **Galaxy S24 Ultra (One UI 7 / One UI 8)** en tu Mac como monitor inalámbrico de baja latencia.

## Arquitectura
- **`android-server/`**: Servidor Java headless (`dex-server.dex`) ejecutado en el Galaxy S24 Ultra mediante `app_process`. Crea un `VirtualDisplay` con decoraciones de sistema para Samsung DeX, codifica el video Zero-Copy en **HEVC/H.264** por hardware (`MediaCodec`), captura audio estéreo a 48 kHz e inyecta mouse/scroll/teclado directamente al `displayId` virtual.
- **`macOS/`**: App nativa Apple Silicon con descubrimiento automático **Bonjour/mDNS**, gestor Wireless ADB, decodificador **VideoToolbox** por hardware, renderizado **Metal Zero-Copy** (`CVMetalTextureCache`), audio en tiempo real (`AVAudioEngine`), portapapeles bidireccional y Menu Bar App.
- **`docs/protocol.md`**: Especificación del protocolo binario v1.

## Cómo compilar y abrir la app

```bash
chmod +x scripts/build-server.sh scripts/bundle-macos-app.sh
./scripts/bundle-macos-app.sh
open dist/DeXMonitor.app
```

## Cómo conectar tu Galaxy S24 Ultra por Wi-Fi (sin cables)

1. En tu Galaxy S24 Ultra: **Ajustes → Acerca del teléfono → Información de software → pulsa 7 veces en Número de compilación**.
2. Ve a **Ajustes → Opciones de desarrollador → Depuración inalámbrica** y actívala (asegúrate de estar en el mismo Wi-Fi que el Mac).
3. Abre **DeXMonitor.app** en tu Mac:
   - La primera vez, pulsa **Emparejar Wi-Fi** en DeXMonitor y en el teléfono entra en **Vincular dispositivo con código de vinculación**. Introduce la IP, puerto y código de 6 dígitos.
   - A partir de ahí, tu S24 Ultra aparecerá automáticamente en **Descubrimiento Wi-Fi automático (mDNS)** o en **Dispositivos disponibles**. Pulsa **Iniciar DeX** y disfrútalo en pantalla completa (`⌃⌘F`).
