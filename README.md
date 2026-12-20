<div align="center">

<img src="docs/images/banner.jpg" alt="DeskLink Banner" width="100%" />

# DeskLink

**برنامج تحكم عن بُعد سريع وآمن وعابر للمنصات بلغة Rust و WebRTC**  
*Fast, Secure, Multi-Platform Remote Desktop built with Rust & WebRTC*

[![Release](https://img.shields.io/badge/Release-v1.0.2-EF443B?style=for-the-badge)](https://github.com/Amr603241/DeskLink/releases/latest)
[![Windows](https://img.shields.io/badge/Windows-10%2F11%20x64-0078D6?style=for-the-badge&logo=windows&logoColor=white)](https://github.com/Amr603241/DeskLink/releases/latest)
[![macOS](https://img.shields.io/badge/macOS-Apple%20Silicon%20%2F%20Intel-000000?style=for-the-badge&logo=apple&logoColor=white)](https://github.com/Amr603241/DeskLink/releases/latest)
[![Linux](https://img.shields.io/badge/Linux-x86__64-FCC624?style=for-the-badge&logo=linux&logoColor=black)](https://github.com/Amr603241/DeskLink/releases/latest)
[![Android](https://img.shields.io/badge/Android-APK%20%2B%20PWA-3DDC84?style=for-the-badge&logo=android&logoColor=white)](https://github.com/Amr603241/DeskLink/releases/latest)
[![iOS](https://img.shields.io/badge/iPhone-PWA%20%2B%20IPA-555555?style=for-the-badge&logo=ios&logoColor=white)](https://github.com/Amr603241/DeskLink/releases/latest)

</div>

---

## التحميل المباشر لجميع المنصات (Downloads)

| المنصة (Platform) | الحزمة الجاهزة (Release Asset) | رابط التحميل |
| :--- | :--- | :--- |
| **Windows (64-bit)** | `DeskLink.exe` / `DeskLink-windows-x64.zip` | [تحميل مباشر (.exe)](https://github.com/Amr603241/DeskLink/releases/latest/download/DeskLink.exe) · [حزمة ZIP](https://github.com/Amr603241/DeskLink/releases/latest/download/DeskLink-windows-x64.zip) |
| **Linux (x86_64)** | `DeskLink-linux-x64.tar.gz` | [تحميل مباشر (.tar.gz)](https://github.com/Amr603241/DeskLink/releases/latest/download/DeskLink-linux-x64.tar.gz) |
| **Android** | `DeskLink-android.apk` + واجهة WebRTC PWA | [تحميل مباشر (.apk)](https://github.com/Amr603241/DeskLink/releases/latest/download/DeskLink-android.apk) |
| **macOS** | `DeskLink-macos.tar.gz` *(يتطلب بناءً على macOS)* | [صفحة الإصدارات](https://github.com/Amr603241/DeskLink/releases/latest) |
| **iPhone (iOS)** | واجهة Safari PWA الفورية + `DeskLink-ios-unsigned.ipa` *(يتطلب Xcode)* | [صفحة الإصدارات](https://github.com/Amr603241/DeskLink/releases/latest) |

> **تشغيل فوري على الهاتف (Android & iPhone):** يقدّم خادم `DeskLink` واجهة تحكم WebRTC متجاوبة مدمجة ([mobile.html](server/static/mobile.html)) بمجرد فتح عنوان الخادم `http://<SERVER_IP>:9000` في متصفح الهاتف أو عبر تطبيق `mobile/`.

---

## الميزات الرئيسية

| الفئة | الميزات المتوفرة |
| :--- | :--- |
| **الاتصال الذكي من أي مكان** | اختيار المسار الأسرع تلقائياً: **LAN ← Tailscale (`100.x.x.x`) ← WebRTC P2P ← TURN/Relay**، مع ربط Tailscale تلقائي بضغطة زر وروابط دعوة سريعة `desklink://connect?...`. |
| **واجهة ثنائية اللغة وتصميم عصري** | واجهة **عربية RTL** سليمة التشكيل والأقواس و**إنجليزية LTR** مع ثيمين فاتح وداكن وشريط تحكم منظّم (`العرض`، `التحكم`، `الأدوات`، `الصلاحيات`). |
| **تعدد الجلسات المستقلة** | فتح عدة جلسات تحكم متزامنة في تبويبات مستقلة (`+`) مع عزل الحالة وعدم استهلاك الـ GPU للتبويبات الخلفية، وضبط الحد الأقصى حسب الترخيص (`max_sessions`). |
| **البث والتحكم العالي الدقة** | وضع **`دقة عالية (High / Crisp)`** بدقة أصلية `100%`، تخطي الإطارات الساكنة (`Frame Diff`) لتقليل استهلاك المعالج والشبكة، دعم كامل لزر **`Win`** واختصاراته، ومعدل تحديث خامة حتى `60 FPS`. |
| **إدارة النظام والأدوات** | **شارة الجودة الحية (HUD)** مع `Ping ms` و`FPS` الفعلي، **مراقب النظام والعمليات**، **السبورة التفاعلية (Live Annotation)**، **دفتر العناوين والمفضلة**، **نقل الملفات**، **الصوت والحافظة والدردشة**، **سجل الجلسات (CSV)**، و**Wake-On-LAN**. |
| **الأمان والترخيص (`Ed25519`)** | وصول غير مراقب محمي بـ **`Argon2id` (مع Salt)** وحماية ضد التخمين (**Rate Limiting**)، قائمة التحكم بالوصول (**ACL**)، **وضع الخصوصية**، وترخيص موقّع رقمياً بـ **Ed25519** مع بصمة الجهاز **HWID**. |

---

## معمارية الاتصال

<div align="center">
<img src="docs/images/architecture.jpg" alt="DeskLink Connection Architecture" width="90%" />
</div>

1. **خادم الإشارة (`server`):** يربط الأجهزة عبر معرّف من 9 أرقام، يشارك عناوين `LAN` و`Tailscale` اختيارياً، ويمرر مصافحة WebRTC (`SDP` و`ICE`) فقط.
2. **قنوات WebRTC المنفصلة:**
   - قناة `video` (`unordered / max_retransmits = 0`) مع إسقاط الإطارات المتأخرة عند امتلاء المخزن المؤقت (`> 256 KiB`).
   - قناة `input` و`control` (`reliable / ordered`) لأحداث الماوس والكيبورد، نقل الملفات، مراقب النظام، الدردشة، والحافظة.
3. **العمل الفوري:** يبدأ `DeskLink` خادماً محلياً مدمجاً على المنفذ `9000` تلقائياً، ويدعم النشر على أي VPS عبر Docker + Caddy + coturn من مجلد [`deploy/`](deploy/README.md).

---

## البناء والتشغيل من المصدر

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

---

## هيكل المشروع (Project Structure)

- **`client/`**: تطبيق سطح المكتب (`DeskLink` و`keygen`) بواجهة `eframe/egui` ووحدات `ui/` و`bridge/` و`capture.rs` و`input_inject.rs`.
- **`server/`**: خادم الإشارة WebSocket وواجهة الهاتف المدمجة ([mobile.html](server/static/mobile.html)).
- **`common/`**: البروتوكول المشترك (`SignalMessage`، `P2pControlMessage`، `InputEvent`).
- **`mobile/`**: مشروع تطبيق الهاتف (Flutter / WebView).
- **`deploy/`**: ملفات النشر الجاهزة عبر Docker + Caddy + coturn ([دليل النشر](deploy/README.md)).

### macOS
```bash
cargo build --workspace --release
```

### تطبيق الهاتف (`mobile/`)
```bash
cd mobile
flutter create --org com.desklink --project-name desklink_mobile .
flutter pub get
flutter build apk --release
```
