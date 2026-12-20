#!/usr/bin/env bash
# DeskLink One-Click Linux Installer
# Usage: curl -fsSL https://raw.githubusercontent.com/Amr603241/DeskLink/main/install.sh | bash
set -euo pipefail

INSTALL_DIR="$HOME/.local/bin"
APP_DIR="$HOME/.local/share/applications"
URL="https://github.com/Amr603241/DeskLink/releases/latest/download/DeskLink-linux-x64.tar.gz"
TMP_TAR="$(mktemp /tmp/desklink-XXXXXX.tar.gz)"

echo "========================================"
echo "    DeskLink - Linux Auto Installer     "
echo "========================================"

mkdir -p "$INSTALL_DIR" "$APP_DIR"

echo "[1/3] Downloading DeskLink-linux-x64.tar.gz..."
curl -fsSL "$URL" -o "$TMP_TAR"

echo "[2/3] Extracting binaries to $INSTALL_DIR..."
tar -xzf "$TMP_TAR" -C "$INSTALL_DIR"
rm -f "$TMP_TAR"
chmod +x "$INSTALL_DIR/DeskLink" "$INSTALL_DIR/server" "$INSTALL_DIR/keygen"

echo "[3/3] Creating desktop launcher..."
cat > "$APP_DIR/desklink.desktop" <<EOF
[Desktop Entry]
Name=DeskLink
Comment=Fast & Secure Remote Desktop
Exec=$INSTALL_DIR/DeskLink
Terminal=false
Type=Application
Categories=Network;RemoteAccess;
EOF

echo ""
echo "DeskLink installed successfully!"
echo "Run: $INSTALL_DIR/DeskLink"
