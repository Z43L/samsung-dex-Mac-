# DeXMonitor — Modo Relay (Fase 5): conectar sin LAN

## El problema

La máquina objetivo pasa a ser un Linux del **campus de 42**: red
capada. En ese entorno, el camino actual (Wireless ADB) no funciona:

- PC y móvil no comparten LAN accesible (Wi-Fi de invitados/alumnos
  separada del cableado, aislamiento entre clientes).
- Multicast/mDNS bloqueado → sin descubrimiento.
- Puertos arbitrarios y conexiones entrantes filtrados; a menudo todo
  el tráfico sale por proxy HTTP solo en 80/443.
- ADB por red exige TCP directo PC↔móvil: imposible.

Descartadas: Bluetooth (ancho de banda ridículo para vídeo 1080p) y
cualquier cosa que exija puertos entrantes en el campus.

## Opciones valoradas

| Opción | ¿Viable? | Notas |
|---|---|---|
| USB (adb clásico) | Quizá | Si el puerto USB del campus pasa datos, es lo más simple. Hay que probarlo UNA vez; David parte de que ADB no se podrá, así que no es el plan. |
| Hotspot del móvil + Wi-Fi del PC | Quizá | Si el PC del campus tiene Wi-Fi usable, el móvil crea la LAN y vuelve el modo normal. Coste cero, depende del hardware/política del campus. |
| **Relay saliente (elegida)** | **Sí** | Ambos lados conectan HACIA FUERA a un servidor nuestro por WSS/443 — el único patrón que atraviesa redes capadas (el de TeamViewer/AnyDesk). El protocolo v1 viaja intacto dentro del túnel. |
| WebRTC (P2P + TURN) | Fase 6 | Menor latencia si el P2P directo funciona entre NATs; si no, cae a TURN (= relay igualmente). Más complejo: señalización, ICE, DTLS. Se evalúa tras el relay. |

## Arquitectura elegida

```
 Galaxy (dex-server) ──WSS saliente──▶  RELAY (Mac de casa + túnel gratis)  ◀──WSS saliente── PC campus (dexmonitor)
        pairing por código de 6 dígitos · el relay es un tubo tonto: empareja y copia bytes
```

- **Relay**: programa Rust diminuto (crate `relay`). Sin estado más
  allá de las parejas vivas; no interpreta el protocolo v1.
- **Emparejamiento**: el lado móvil se registra con un código de 6
  dígitos (lo muestra el servidor Android al arrancar en modo relay);
  el PC introduce el código y queda emparejado. Un código = una pareja
  (un canal de vídeo + uno de control, como los puertos 27190/27191).
- **Transporte**: WebSocket Secure sobre 443 con soporte de proxy
  HTTPS (CONNECT) en ambos extremos — máxima compatibilidad con redes
  que solo dejan salir HTTPS. El prototipo de esta fase habla TCP
  plano en local para probar el núcleo (emparejar + copiar); la
  envoltura WSS/proxy es la Fase 5b.
- **En el móvil**: el dex-server gana un modo saliente (hilo que abre
  la conexión al relay y la puentea a sus propios sockets locales);
  no cambia nada del pipeline de vídeo/audio/input.
- **En el PC**: la crate `session` ya abstrae el transporte
  (`Link`/`Connector`): se añade `RelayConnector` junto al
  `WifiConnector` actual. La máquina de estados, la reconexión y el
  bitrate adaptativo se reutilizan tal cual — de hecho brillan más
  aquí: si el relay o la red caen, la sesión se re-empareja sola.

## Seguridad

- El protocolo v1 nació para un túnel ADB con TLS; sobre relay hay
  que añadir cifrado propio:
  - 5b: TLS hacia el relay en ambos lados (el relay vería texto
    plano; aceptable solo como paso intermedio).
  - 5c: **cifrado extremo a extremo** con clave derivada del código
    de emparejamiento + sal por sesión mostrada en ambas pantallas
    (estilo código SAS): el relay pasa a ser ciego.
- El código de emparejamiento caduca a los 10 min y es de un solo uso.

## Latencia esperada (honesta)

**Sin VPS (decisión 2026-12-02)**: el relay se ejecuta en el Mac de
casa y se expone con un túnel gratuito de Cloudflare
(`cloudflared tunnel --url`, URL `https://*.trycloudflare.com`) o
Tailscale Funnel (URL `*.ts.net` estable). El relay escucha solo en
localhost en modo WebSocket (`--ws`); el túnel termina el TLS, así
que el relay no gestiona certificados. Arranque en un comando:
`linux/relay-hosting/start-relay-mac.sh`. Detalle en
`linux/relay-hosting/README.md`.

Relay en un VPS en España/UE cercano: PC→relay→móvil añade
~20–50 ms sobre el RTT base. DeX de escritorio sigue siendo usable
(ofimática, código); no es apto para juego rápido. WebRTC (Fase 6)
solo mejorará esto si consigue P2P directo.

## Alojamiento del relay

- Oracle Cloud Always Free (la cuenta que David tiene pendiente para
  el node-fleet): una instancia pequeña basta (el relay copia bytes;
  el coste es ancho de banda: 15–35 Mbps por sesión).
- Alternativa: cualquier VPS de 4–5 €/mes en España.

## Fases

- **5a ✅** Núcleo del relay: emparejamiento por código + tubo de
  bytes, con test de integración que hace pasar frames reales del
  protocolo v1 (este documento + crate `relay`).
- **5b** Envoltura WSS/443 + proxy CONNECT en relay y cliente;
  despliegue en el VPS; `RelayConnector` en la app.
- **5c** Modo saliente en el servidor Android + E2E.
- **6 (opcional)** WebRTC si la latencia del relay se queda corta.
