#!/usr/bin/env bash
set -euo pipefail

# فتح المنافذ المطلوبة لـ DeskLink (Caddy SSL + Signaling + coturn TURN/STUN) على Linux VPS
if command -v ufw >/dev/null 2>&1; then
  echo "[+] Configuring UFW firewall rules..."
  sudo ufw allow 80/tcp comment "DeskLink Caddy HTTP/ACME"
  sudo ufw allow 443/tcp comment "DeskLink Caddy HTTPS/WSS"
  sudo ufw allow 443/udp comment "DeskLink Caddy HTTP/3"
  sudo ufw allow 3478/tcp comment "DeskLink coturn STUN/TURN TCP"
  sudo ufw allow 3478/udp comment "DeskLink coturn STUN/TURN UDP"
  sudo ufw allow 49152:49200/udp comment "DeskLink coturn WebRTC Relay"
  sudo ufw status verbose
elif command -v firewall-cmd >/dev/null 2>&1; then
  echo "[+] Configuring firewalld rules..."
  sudo firewall-cmd --permanent --add-port=80/tcp
  sudo firewall-cmd --permanent --add-port=443/tcp
  sudo firewall-cmd --permanent --add-port=443/udp
  sudo firewall-cmd --permanent --add-port=3478/tcp
  sudo firewall-cmd --permanent --add-port=3478/udp
  sudo firewall-cmd --permanent --add-port=49152-49200/udp
  sudo firewall-cmd --reload
  sudo firewall-cmd --list-ports
else
  echo "[!] Neither ufw nor firewalld found. Open ports 80/tcp, 443/tcp+udp, 3478/tcp+udp, 49152-49200/udp manually."
  exit 1
fi

echo "[+] All DeskLink ports opened successfully."
