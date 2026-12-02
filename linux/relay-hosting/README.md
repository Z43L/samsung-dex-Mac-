# Relay sin VPS (gratis)

El relay es un tubo tonto: no necesita servidor propio. Opciones
gratuitas, de mejor a peor encaje:

1. **Cloudflare Tunnel (quick tunnel)** — `start-relay-mac.sh`:
   relay en el Mac de casa + `cloudflared tunnel --url`, URL pública
   `https://*.trycloudflare.com` con TLS de Cloudflare. La app se
   conecta por `wss://` a esa URL. Gratis, sin cuenta; la URL cambia
   al rearrancar el túnel.
2. **Tailscale Funnel** — si el Mac ya está en la tailnet:
   `tailscale funnel 4430` expone el relay como
   `https://<mac>.<tailnet>.ts.net` (URL estable). También gratis.
3. **Cloudflare Tunnel con dominio propio** (~10 €/año): URL fija
   `wss://relay.tudominio.com`. Solo si el cambio de URL molesta.

El relay escucha SOLO en localhost en modo `--ws`; el túnel termina
el TLS y le pasa WebSocket en claro. La app del campus usa la URL
`wss://…` del túnel y, si la red obliga, el proxy HTTPS del campus
(`HTTPS_PROXY`, con CONNECT) — soportado en el `RelayConnector`.

Pendiente (Fase 5c): el modo saliente en el servidor Android para
que el móvil también se conecte al relay con el mismo código.
