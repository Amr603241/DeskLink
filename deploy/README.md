# نشر DeskLink على Linux VPS (Signaling + TURN + SSL)

يوفّر هذا المجلد تشغيل خادم الإشارة (`desklink-server`) مع خادم `coturn` (TURN/STUN) و`Caddy` للحصول على شهادة SSL تلقائية وتشغيل `wss://` عبر الإنترنت.

## 1. المتطلبات على الخادم (VPS)
- Docker و Docker Compose.
- نطاق (Domain) يشير سجل `A` الخاص به إلى `PUBLIC_IP` للخادم.
- فتح المنافذ التالية في الجدار الناري (Firewall):
  - `80/tcp` و `443/tcp` (لـ Caddy SSL و `wss://`).
  - `3478/tcp` و `3478/udp` (لـ STUN/TURN).
  - `49152-49200/udp` (لنطاق Relay الخاص بـ WebRTC).
  - أو شغّل السكربت التلقائي على الخادم:
    ```bash
    chmod +x open-ports.sh && ./open-ports.sh
    ```

## 2. التشغيل على الخادم
انسخ ملف المتغيرات وعدّل القيم الخاصة بك:
```bash
cd deploy
cp .env.example .env
nano .env
```

ثم شغّل جميع الخدمات بأمر واحد:
```bash
docker compose up -d --build
```

للتحقق من السجلات:
```bash
docker compose logs -f
```

## 3. بناء `client.exe` ليتصل تلقائياً بخادمك
على جهاز Windows، مرّر رابط `wss://` الخاص بنطاقك أثناء البناء ليعمل البرنامج بدون أي إعدادات يدوية من المستخدم:
```powershell
$env:DESKLINK_DEFAULT_SERVER = "wss://YOUR_DOMAIN"
cargo build -p client --release --offline
```

ولضمان الاتصال خلف شبكات 4G/5G والجدران النارية الصارمة، أدخل في **الإعدادات ← الاتصال** داخل العميل:
- **TURN Server:** `turn:YOUR_DOMAIN:3478` (أو `turn:YOUR_PUBLIC_IP:3478`)
- **TURN Username / Password:** نفس قيم `TURN_USER` و `TURN_PASS` في `.env`.
