#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
OUT_APK="${1:-$REPO_ROOT/DeskLink-android.apk}"
SDK_ROOT="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Android/Sdk}}"
BT_VER="$(ls -1 "$SDK_ROOT/build-tools" | sort -V | tail -n1)"
PLAT_VER="$(ls -1 "$SDK_ROOT/platforms" | sort -V | tail -n1)"
BT="$SDK_ROOT/build-tools/$BT_VER"
AJAR="$SDK_ROOT/platforms/$PLAT_VER/android.jar"

BUILD_DIR="$SCRIPT_DIR/build"
ASSETS_DIR="$BUILD_DIR/assets"
rm -rf "$BUILD_DIR"
mkdir -p "$BUILD_DIR/gen" "$BUILD_DIR/classes" "$BUILD_DIR/dex" "$ASSETS_DIR" "$(dirname "$OUT_APK")"

# Single Source of Truth: copy server/static/mobile.html
cp "$REPO_ROOT/server/static/mobile.html" "$ASSETS_DIR/index.html"

"$BT/aapt2" compile --dir "$SCRIPT_DIR/res" -o "$BUILD_DIR/res.zip"
"$BT/aapt2" link --manifest "$SCRIPT_DIR/AndroidManifest.xml" -I "$AJAR" -R "$BUILD_DIR/res.zip" -A "$ASSETS_DIR" -o "$BUILD_DIR/unaligned.apk" --java "$BUILD_DIR/gen"

mapfile -t JAVA_FILES < <(find "$SCRIPT_DIR/src" "$BUILD_DIR/gen" -name "*.java")
javac --release 11 -encoding UTF-8 -classpath "$AJAR" -d "$BUILD_DIR/classes" "${JAVA_FILES[@]}"

mapfile -t CLASS_FILES < <(find "$BUILD_DIR/classes" -name "*.class")
"$BT/d8" --min-api 24 --lib "$AJAR" --output "$BUILD_DIR/dex" "${CLASS_FILES[@]}"

jar -uf "$BUILD_DIR/unaligned.apk" -C "$BUILD_DIR/dex" classes.dex
"$BT/zipalign" -f -p 4 "$BUILD_DIR/unaligned.apk" "$BUILD_DIR/aligned.apk"

KEYSTORE="$BUILD_DIR/desklink.jks"
keytool -genkeypair -v -keystore "$KEYSTORE" -storepass desklink -keypass desklink -alias desklink \
  -keyalg RSA -keysize 2048 -validity 10000 -dname "CN=DeskLink, OU=Mobile, O=DeskLink, L=Local, ST=Local, C=US"

"$BT/apksigner" sign --ks "$KEYSTORE" --ks-pass pass:desklink --key-pass pass:desklink --out "$OUT_APK" "$BUILD_DIR/aligned.apk"
"$BT/apksigner" verify --print-certs "$OUT_APK"
echo "Built APK: $OUT_APK"
