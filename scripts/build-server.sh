#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export JAVA_HOME="${JAVA_HOME:-/opt/homebrew/opt/openjdk@17}"
export PATH="$JAVA_HOME/bin:$PATH"
SDK_ROOT="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
ANDROID_JAR="$SDK_ROOT/platforms/android-35/android.jar"
D8_BIN="$SDK_ROOT/build-tools/35.0.0/d8"

if [[ ! -f "$ANDROID_JAR" ]]; then
  echo "Error: android-35 platform not found at $ANDROID_JAR" >&2
  exit 1
fi
if [[ ! -x "$D8_BIN" ]]; then
  echo "Error: d8 not found at $D8_BIN" >&2
  exit 1
fi

BUILD_DIR="$ROOT_DIR/android-server/build"
CLASSES_DIR="$BUILD_DIR/classes"
OUT_DIR="$BUILD_DIR/dex"
rm -rf "$BUILD_DIR"
mkdir -p "$CLASSES_DIR" "$OUT_DIR"

echo "==> Compiling Android server Java sources..."
SOURCES=()
while IFS= read -r -d '' f; do
  SOURCES+=("$f")
done < <(find "$ROOT_DIR/android-server/src/main/java" -name "*.java" -print0)

"$JAVA_HOME/bin/javac" \
  --release 11 \
  -cp "$ANDROID_JAR" \
  -d "$CLASSES_DIR" \
  "${SOURCES[@]}"

echo "==> Packaging classes and converting to Dalvik DEX via d8..."
"$JAVA_HOME/bin/jar" cf "$BUILD_DIR/server.jar" -C "$CLASSES_DIR" .
"$D8_BIN" \
  --min-api 31 \
  --lib "$ANDROID_JAR" \
  --output "$OUT_DIR" \
  "$BUILD_DIR/server.jar"

cp "$OUT_DIR/classes.dex" "$BUILD_DIR/dex-server.dex"
echo "==> Built: $BUILD_DIR/dex-server.dex ($(du -h "$BUILD_DIR/dex-server.dex" | awk '{print $1}'))"
