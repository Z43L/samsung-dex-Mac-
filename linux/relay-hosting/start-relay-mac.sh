#!/bin/bash
# Relay DeXMonitor SIN VPS (gratis) — se ejecuta en el Mac de casa.
#
# Arranca el relay en modo WebSocket (solo localhost) y lo expone a
# internet con un túnel de Cloudflare (quick tunnel, gratis, sin
# cuenta). Imprime la URL wss:// que hay que poner:
#   - en la app del campus (campo "Relay"), y
#   - en el móvil cuando tenga el modo saliente (Fase 5c).
# La URL cambia en cada arranque (es el precio de no tener dominio);
# el código de emparejamiento de 6 dígitos no cambia el flujo.
#
# Requisitos: cloudflared (brew install cloudflared) y el binario
# dexmonitor-relay compilado (cargo build -p relay --release).
set -euo pipefail

RELAY_BIN="${RELAY_BIN:-$HOME/dexmonitor-relay}"
PORT="${RELAY_PORT:-4430}"

if [ ! -x "$RELAY_BIN" ]; then
  echo "Falta el binario del relay en $RELAY_BIN (RELAY_BIN=... para otra ruta)" >&2
  exit 1
fi
command -v cloudflared >/dev/null || { echo "Falta cloudflared: brew install cloudflared" >&2; exit 1; }

"$RELAY_BIN" --ws "127.0.0.1:$PORT" &
RELAY_PID=$!
trap 'kill $RELAY_PID 2>/dev/null || true' EXIT

echo "Relay local en 127.0.0.1:$PORT — abriendo túnel de Cloudflare…"
echo "Busca la línea con https://*.trycloudflare.com y úsala como wss:// en la app."
cloudflared tunnel --url "http://127.0.0.1:$PORT"
