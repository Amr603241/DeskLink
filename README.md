<div align="center">

<img src="docs/images/banner.jpg" alt="DeskLink Banner" width="100%" />

# DeskLink

**منصة تحكم عن بُعد سريعة وآمنة ومجانية بالكامل بلغة Rust و WebRTC — بدون حسابات سحابية وبدون تتبع**  
*Fast, Secure, Self-Hosted Multi-Platform Remote Desktop built with Rust & WebRTC — Zero Cloud Accounts, Zero Telemetry*

[![Release](https://img.shields.io/badge/Release-v1.0.4-EF443B?style=for-the-badge)](https://github.com/Amr603241/DeskLink/releases/latest)
[![License](https://img.shields.io/badge/License-MIT-22C55E?style=for-the-badge)](LICENSE)
[![Rust](https://img.shields.io/badge/Built%20with-Rust-000000?style=for-the-badge&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![WebRTC](https://img.shields.io/badge/Transport-WebRTC%20P2P-0284C7?style=for-the-badge)](https://webrtc.org/)
[![Zero Telemetry](https://img.shields.io/badge/Privacy-Zero%20Telemetry-7C3AED?style=for-the-badge)](#الأمان-والخصوصية--security--privacy)

[![Windows](https://img.shields.io/badge/Windows-10%2F11%20x64-0078D6?style=for-the-badge&logo=windows&logoColor=white)](https://github.com/Amr603241/DeskLink/releases/latest/download/DeskLink.exe)
[![Linux](https://img.shields.io/badge/Linux-x86__64-FCC624?style=for-the-badge&logo=linux&logoColor=black)](https://github.com/Amr603241/DeskLink/releases/latest/download/DeskLink-linux-x64.tar.gz)
[![Android](https://img.shields.io/badge/Android-APK%20%2B%20PWA-3DDC84?style=for-the-badge&logo=android&logoColor=white)](https://github.com/Amr603241/DeskLink/releases/latest/download/DeskLink-android.apk)

</div>

---

## التحميل والتثبيت السريع | Download & 1-Click Install

### التثبيت التلقائي بضغطة واحدة (1-Click Install)

- **Windows (PowerShell):** يثبّت البرنامج في `%LOCALAPPDATA%\DeskLink`، ينشئ اختصارات سطح المكتب وقائمة ابدأ، يفتح منافذ الجدار الناري (`9000/TCP` و`9001/UDP`)، ويشغّله فوراً:
  ```powershell
  irm https://raw.githubusercontent.com/Amr603241/DeskLink/main/install.ps1 | iex
  ```
- **Linux (Ubuntu / Debian):** يثبّت `DeskLink` و`server` و`keygen` في `~/.local/bin` ويضيف أيقونة في قائمة التطبيقات:
  ```bash
  curl -fsSL https://raw.githubusercontent.com/Amr603241/DeskLink/main/install.sh | bash
  ```

### التحميل المباشر للحزم (Direct Downloads — `v1.0.4`)

| المنصة (Platform) | الحزمة الجاهزة (Release Asset) | رابط التحميل المباشر | ملاحظات التشغيل |
| :--- | :--- | :--- | :--- |
| **Windows (64-bit)** | `DeskLink.exe` / `DeskLink-windows-x64.zip` | [تحميل مباشر (.exe)](https://github.com/Amr603241/DeskLink/releases/latest/download/DeskLink.exe) · [حزمة ZIP](https://github.com/Amr603241/DeskLink/releases/latest/download/DeskLink-windows-x64.zip) | يعمل مباشرة (Portable) مع خيار تثبيت بضغطة زر وأوامر `CLI` |
| **Linux (x86_64)** | `DeskLink-linux-x64.tar.gz` | [تحميل مباشر (.tar.gz)](https://github.com/Amr603241/DeskLink/releases/latest/download/DeskLink-linux-x64.tar.gz) | يضم `DeskLink` و`server` و`keygen` |
| **Android** | `DeskLink-android.apk` + WebRTC PWA | [تحميل مباشر (.apk)](https://github.com/Amr603241/DeskLink/releases/latest/download/DeskLink-android.apk) | تطبيق أصلي كامل مع اكتشاف Wi-Fi التلقائي + تحديث آمن (`FileProvider`) |

---

## لماذا DeskLink؟ (مقارنة شاملة | Feature Comparison)

| الميزة / Feature | **DeskLink** | **AnyDesk** | **TeamViewer** | **TailRemote** |
| :--- | :---: | :---: | :---: | :---: |
| **مفتوح المصدر وبدون حساب سحابي (Self-hosted & P2P)** | ✅ | ❌ | ❌ | ✅ |
| **Zero Telemetry / بدون قيود تجارية أو إعلانات** | ✅ | ❌ | ❌ | ✅ |
| **اختيار المسار الذكي (`LAN` ← `Tailscale` ← `P2P` ← `TURN`)** | ✅ | جزئي | جزئي | Tailscale فقط |
| **واجهة عربية `RTL` كاملة + إنجليزية `100%`** | ✅ | جزئي | جزئي | ❌ |
| **تطبيق أندرويد أصلي (`APK`) + واجهة `WebRTC PWA`** | ✅ | APK فقط | APK فقط | PWA فقط |
| **وضع `Touchpad` + `Pinch-to-Zoom` + `FAB` عائم + شريط مفاتيح** | ✅ | ✅ | ✅ | أساسي |
| **أوضاع البث (`Maxxing` / `Balanced` / `Data Saver`) + `Dirty Rects 8x8`** | ✅ | ✅ | ✅ | ✅ |
| **وضع الطرفية الصامت (`Headless Terminal`) بدون بث فيديو** | ✅ | ❌ | ❌ | ✅ |
| **شاشة الخصوصية الحقيقية (`Privacy Screen`) + حجب الإدخال المحلي** | ✅ | ✅ | ✅ | ❌ |
| **الحافظة الغنية للصور (`Rich Image Clipboard` حتى `2 MB`)** | ✅ | ✅ | ✅ | ❌ |
| **تعدد الشاشات (`Multi-Monitor Side-by-Side / PiP`) + الطباعة عن بُعد** | ✅ | ✅ | ✅ | ❌ |
| **إسقاط الملفات الثلاثي (`3-Zone Drop`: Downloads / Desktop / Clipboard)** | ✅ | ❌ | ❌ | ✅ |
| **مراقب النظام والعمليات (`CPU / RAM / Disk` + إنهاء التطبيقات)** | ✅ | ❌ | جزئي | ✅ |
| **السبورة التفاعلية + الليزر + تسجيل `MP4` مع طوابع زمنية + `CSV`** | ✅ | سبورة فقط | سبورة فقط | ❌ |
| **واجهة الأتمتة المحلية (`Local API / n8n Webhook`) + `CLI`** | ✅ | محدود | محدود | ✅ |
| **تشفير `PBKDF2` + صلاحيات دقيقة (`RBAC`) + ترخيص `Ed25519`** | ✅ | مغلق | مغلق | Tailscale ACL |

---

## معمارية الاتصال المشفّر (Architecture)

```mermaid
flowchart LR
    V["المتحكم (Windows / Linux / Android APK / PWA)"] -->|"1. اكتشاف المسار الأسرع"| R{"Routing Engine"}
    R -->|"أولوية 1"| LAN["LAN المباشر (UDP 9001 / TCP 9000)"]
    R -->|"أولوية 2"| TS["Tailscale Mesh (100.x.y.z)"]
    R -->|"أولوية 3"| STUN["WebRTC P2P (STUN)"]
    R -->|"أولوية 4"| TURN["coturn TURN / Relay"]

    LAN & TS & STUN & TURN -->|"DTLS / SCTP Encrypted Peer-to-Peer"| H["المضيف (DeskLink Host)"]
    H -->|"video (Unordered + Frame Diff)"| V
    V -->|"input (Reliable Mouse/Win/Shortcuts)"| H
    V <-->|"control (Ping RTT / Stats / Files / Whiteboard)"| H
    H -->|"audio (PCM Stream)"| V
```

<div align="center">
<img src="docs/images/architecture.jpg" alt="DeskLink Connection Architecture" width="88%" />
</div>

---

## الميزات الرئيسية (Key Features)

- **الاتصال الذكي بضغطة واحدة:** يختار تلقائياً المسار الأسرع (`LAN` ← `Tailscale` ← `WebRTC P2P` ← `TURN/Relay`)، مع ربط `Tailscale` التلقائي وروابط دعوة سريعة `desklink://connect?...` ورابط فوري لواجهة الهاتف `http://<IP>:9000`.
- **أداء عالٍ بدون تجمّد (`Dirty Rects 8x8`):** تخطي الإطارات الساكنة وكشف المناطق المتغيرة على مستوى كتل `8x8` مع إعادة إرسال دوري كل `1.5s`، إسقاط الإطارات المتأخرة (`Backpressure`)، ومنع سكون الجهاز المضيف تلقائياً أثناء الجلسة (`Sleep Inhibit`).
- **وضع الطرفية الصامت (`Headless Terminal`):** تنفيذ الأوامر عن بُعد (`PowerShell` / `CMD` / `sh`) وتصفح الملفات عبر قناة `control` **دون تشغيل بث الفيديو** لتوفير استهلاك الشبكة والمعالج.
- **شاشة الخصوصية الحقيقية (`Privacy Screen`):** تغطية شاشة المضيف وحجب الإدخال المحلي بأمان، مع حارس استعادة تلقائي (`Drop` guard) عند انقطاع الجلسة أو الضغط على اختصار الطوارئ (`Esc` / `Ctrl+Alt+Del`).
- **صلاحيات دقيقة (`Granular Permissions`):** قوالب جاهزة (`FullAccess` / `SupportNoFiles` / `Default` / `ViewOnly`) مع نافذة موافقة تفصيلية للتحكم والملفات والصوت والحافظة.
- **الحافظة الغنية وتعدد الشاشات والطباعة:** مزامنة الصور حتى `2 MB` بجانب النصوص، عرض عدة شاشات (`Side-by-Side` أو `PiP`)، وإرسال مهام الطباعة عن بُعد إلى طابعة المتحكم.
- **ترقية مسجّل الجلسات (`Timestamps + MP4`):** تسجيل الجلسات مع طوابع زمنية دقيقة وتحويل تلقائي إلى `MP4` عند توفر `ffmpeg`.
- **أوضاع البث الفورية:** تبديل مباشر أثناء الجلسة بين **`Data Saver`**، **`Balanced`**، و**`Maxxing`** دون قطع الاتصال.
- **إسقاط الملفات الثلاثي (`3-Zone File Drop`):** سحب أي ملف فوق نافذة الجلسة يعرض 3 مناطق واضحة للإرسال إلى **التنزيلات** أو **سطح المكتب** أو **الحافظة** مباشرة.
- **تطبيق أندرويد احترافي (`DeskLink-android.apk`):**
  - تصميم مطابق لـ AnyDesk Mobile مع اكتشاف تلقائي للأجهزة على Wi-Fi، وقائمة إعدادات `Drill-down` من 12 تبويباً.
  - وضع **Touchpad** مع مؤشر مرئي + **Direct Touch** + **Pinch-to-Zoom** + **2-Finger Scroll** + **Long-Press** للنقر الأيمن.
  - زر دائري عائم قابل للسحب (`FAB`)، شريط مفاتيح سريعة فوق الكيبورد (`Ctrl`, `Alt`, `Win`, `Esc`, `Tab`, `Del`, الأسهم، `F1–F12`)، صوت مباشر (`AudioContext`)، دردشة، وحافظة.
  - خدمة خلفية (`Foreground Service`) مع زر قطع الاتصال في الإشعار، وتحديث تلقائي آمن عبر `FileProvider`.
- **إدارة وأدوات متكاملة:** تعدد الجلسات المستقلة، دعم كامل لزر `Win` واختصاراته، مراقب موارد حية مع إنهاء العمليات عن بُعد، السبورة التفاعلية والليزر، تسجيل الجلسات، سجل تدقيق `CSV`، و`Wake-on-LAN`.

---

## مرجع أوامر الطرفية (`CLI Reference`)

يدعم `DeskLink.exe` أوامر الطرفية السريعة بدون تعطيل الواجهة الرسومية عند التشغيل العادي:

```powershell
# عرض حالة الجهاز، المعرف، عنوان LAN و Tailscale، ورابط الـ PWA بصيغة Key: Value
DeskLink status

# فتح الواجهة والاتصال مباشرة بمعرّف 9 أرقام أو رابط دعوة
DeskLink connect 401523314

# إرسال حزمة Wake-on-LAN لجهاز محفوظ بالاسم أو بعنوان MAC مباشرة
DeskLink wake AA:BB:CC:DD:EE:FF
```

---

## واجهة الأتمتة المحلية (`Local API / n8n Webhook`)

يوفر DeskLink خادم HTTP محلي خفيف على العنوان الافتراضي **`127.0.0.1:9099`** (معطّل افتراضياً ويمكن تفعيله وتوليد رمز الأمان الخاص به من **الإعدادات ← الاتصال**). تُوثّق جميع الطلبات عبر الهيدر `Authorization: Bearer <TOKEN>`.

```bash
# 1. قراءة حالة الجهاز والموارد وعنوان الشبكة (GET /api/status)
curl -H "Authorization: Bearer YOUR_TOKEN" http://127.0.0.1:9099/api/status

# 2. إيقاظ جهاز محفوظ أو بعنوان MAC عبر Wake-on-LAN (POST /api/wake)
curl -X POST http://127.0.0.1:9099/api/wake \
  -H "Authorization: Bearer YOUR_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"target":"AA:BB:CC:DD:EE:FF"}'
```

---

## الأمان والخصوصية (Security & Privacy)

- **تشفير طرف لطرف (E2E):** جميع بيانات الشاشة، الإدخال، الصوت، والملفات تمر مباشرة عبر قنوات WebRTC المشفّرة (`DTLS 1.2+ / SRTP`) ولا تمر عبر خادم الإشارة.
- **حماية الوصول غير المراقب:** تخزين كلمة المرور بتجزئة `PBKDF2-HMAC-SHA256` مملّحة (`Salt`) مع حماية `Rate Limiting` ضد محاولات التخمين.
- **صلاحيات دقيقة (RBAC):** قوالب جاهزة (`وصول كامل` / `افتراضي` / `مشاهدة فقط`)، قائمة تحكم بالوصول (`ACL Allowlist`)، ووضع الخصوصية لتعتيم شاشة المضيف.
- **تراخيص موقّعة رقمياً (`Ed25519`):** ربط بالمعرف والحد الأقصى للجلسات وبصمة الجهاز (`HWID`).

---

## البناء من المصدر (Build from Source)

### Windows
```powershell
cargo test --workspace --offline
cargo build --workspace --release --offline
# المخرجات: target\release\DeskLink.exe و server.exe و keygen.exe
```

### Linux (Ubuntu / Debian)
```bash
sudo apt-get update && sudo apt-get install -y \
  libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev \
  libxcb-randr0-dev libxkbcommon-dev libssl-dev libgtk-3-dev \
  libasound2-dev libx11-dev libxrandr-dev libxi-dev libxext-dev \
  libxfixes-dev libxtst-dev libxdo-dev libwayland-dev pkg-config
cargo build --workspace --release
```

### Android APK (`mobile/android-native/`)
```powershell
# على Windows (يستخدم server/static/mobile.html كمصدر وحيد)
powershell -NoProfile -ExecutionPolicy Bypass -File mobile/android-native/build-apk.ps1
```
```bash
# على Linux / CI
bash mobile/android-native/build-apk.sh DeskLink-android.apk
```

### نشر خادم الإشارة وTURN على VPS ([`deploy/`](deploy/README.md))
```bash
cd deploy && cp .env.example .env && docker compose up -d --build
```
