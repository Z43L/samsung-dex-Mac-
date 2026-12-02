#!/usr/bin/env bash
# Fase 4 — AppImage de DeXMonitor Linux.
#
# Regla 2 de David aplicada al paquete: el AppImage lleva DENTRO el
# binario, sus librerías, el adb vendorizado y el dex-server.dex. No
# usa el adb del sistema (ni aunque exista): AppRun exporta
# DEXMONITOR_VENDOR_DIR y DEXMONITOR_DEX apuntando al bundle, y
# core-adb tiene prohibido el fallback al sistema.
#
# Uso: linux/build-appimage.sh   (desde cualquier cwd)
# Salida: linux/dist/DeXMonitor-x86_64.AppImage
set -euo pipefail

PROJECT="$(cd "$(dirname "$0")/.." && pwd)"
CLIENT="$PROJECT/linux/client"
APPDIR="$PROJECT/linux/dist/DeXMonitor.AppDir"
OUT="$PROJECT/linux/dist/DeXMonitor-x86_64.AppImage"
DEVROOT="${DEX_DEVROOT:-$HOME/workspace/.local/devroot}"

export RUSTUP_HOME="${RUSTUP_HOME:-$HOME/workspace/.local/rustup}"
export CARGO_HOME="${CARGO_HOME:-$HOME/workspace/.local/cargo}"
export PATH="$CARGO_HOME/bin:$PATH"
export PKG_CONFIG_PATH="$DEVROOT/usr/lib/x86_64-linux-gnu/pkgconfig"

echo "== build release =="
(cd "$CLIENT" && DEX_DEVROOT="$DEVROOT" cargo build --offline --release -p app)

echo "== AppDir =="
rm -rf "$APPDIR"
mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/lib" \
         "$APPDIR/usr/lib/dexmonitor/vendor" \
         "$APPDIR/usr/share/glib-2.0/schemas" \
         "$APPDIR/usr/share/icons/hicolor/scalable/apps" \
         "$APPDIR/usr/share/glvnd/egl_vendor.d"

BIN="$CLIENT/target/release/dexmonitor"
cp "$BIN" "$APPDIR/usr/bin/dexmonitor"

# Librerías: todo lo que ldd resuelve (con el devroot delante para
# GTK/FFmpeg) excepto el núcleo que siempre aporta el host.
EXCLUDE='^(libc\.so\.6|libm\.so\.6|libdl\.so\.2|libpthread\.so\.0|librt\.so\.1|libgcc_s\.so\.1|ld-linux.*)$'
LD_LIBRARY_PATH="$DEVROOT/usr/lib/x86_64-linux-gnu" ldd "$BIN" \
  | awk '/=> \//{print $3} /^\//{print $1}' | sort -u | while read -r lib; do
    base="$(basename "$lib")"
    [[ "$base" =~ $EXCLUDE ]] && continue
    cp -L "$lib" "$APPDIR/usr/lib/$base"
  done
# Mesa EGL se carga por dlopen (no sale en ldd): se incluye a mano.
cp -L "$DEVROOT/usr/lib/x86_64-linux-gnu/libEGL_mesa.so.0" "$APPDIR/usr/lib/" 2>/dev/null || true
cp "$DEVROOT/usr/share/glvnd/egl_vendor.d/50_mesa.json" "$APPDIR/usr/share/glvnd/egl_vendor.d/" 2>/dev/null || true

# Regla 2: adb vendorizado + dex dentro del paquete.
cp "$PROJECT/linux/vendor/adb" "$APPDIR/usr/lib/dexmonitor/vendor/adb"
chmod +x "$APPDIR/usr/lib/dexmonitor/vendor/adb"
cp "$PROJECT/linux/vendor/NOTICE-adb.txt" "$APPDIR/usr/lib/dexmonitor/vendor/"
cp "$PROJECT/android-server/build/dex-server.dex" "$APPDIR/usr/lib/dexmonitor/dex-server.dex"

# Esquemas GSettings de GTK4 (visor de archivos y cía).
cp "$DEVROOT/usr/share/glib-2.0/schemas/"*.gschema.xml "$APPDIR/usr/share/glib-2.0/schemas/" 2>/dev/null || true
glib-compile-schemas "$APPDIR/usr/share/glib-2.0/schemas"

# .desktop + icono
cat > "$APPDIR/dexmonitor.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=DeXMonitor
Comment=Samsung DeX en tu escritorio Linux, por Wi-Fi
Exec=dexmonitor
Icon=dexmonitor
Categories=Utility;RemoteAccess;
Terminal=false
EOF
cp "$APPDIR/dexmonitor.desktop" "$APPDIR/usr/share/applications.desktop" 2>/dev/null || true
mkdir -p "$APPDIR/usr/share/applications"
cp "$APPDIR/dexmonitor.desktop" "$APPDIR/usr/share/applications/"
cat > "$APPDIR/dexmonitor.svg" <<'EOF'
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 128 128">
  <rect x="6" y="18" width="88" height="60" rx="6" fill="#2b2f36"/>
  <rect x="12" y="24" width="76" height="48" rx="3" fill="#4da3ff"/>
  <rect x="44" y="78" width="12" height="10" fill="#2b2f36"/>
  <rect x="30" y="88" width="40" height="6" rx="3" fill="#2b2f36"/>
  <rect x="94" y="34" width="26" height="52" rx="6" fill="#2b2f36"/>
  <rect x="98" y="40" width="18" height="34" rx="2" fill="#7dd87d"/>
  <circle cx="107" cy="80" r="2.4" fill="#9aa4b0"/>
</svg>
EOF
cp "$APPDIR/dexmonitor.svg" "$APPDIR/usr/share/icons/hicolor/scalable/apps/dexmonitor.svg"

# AppRun: entorno cerrado al bundle.
cat > "$APPDIR/AppRun" <<'EOF'
#!/bin/sh
APPDIR="$(dirname "$(readlink -f "$0")")"
export LD_LIBRARY_PATH="$APPDIR/usr/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export DEXMONITOR_VENDOR_DIR="$APPDIR/usr/lib/dexmonitor/vendor"
export DEXMONITOR_DEX="$APPDIR/usr/lib/dexmonitor/dex-server.dex"
export GSETTINGS_SCHEMA_DIR="$APPDIR/usr/share/glib-2.0/schemas"
export __EGL_VENDOR_LIBRARY_DIRS="$APPDIR/usr/share/glvnd/egl_vendor.d"
exec "$APPDIR/usr/bin/dexmonitor" "$@"
EOF
chmod +x "$APPDIR/AppRun"

chmod -R a+rX "$APPDIR"
echo "== appimagetool =="
TOOL="$HOME/workspace/.local/bin/appimagetool"
if [ ! -x "$TOOL" ]; then
  mkdir -p "$(dirname "$TOOL")"
  curl -sL -o "$TOOL" "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage"
  chmod +x "$TOOL"
fi
ARCH=x86_64 "$TOOL" --appimage-extract-and-run "$APPDIR" "$OUT" 2>/dev/null || \
  ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "$TOOL" "$APPDIR" "$OUT"
echo "OK: $OUT"
ls -lh "$OUT"
