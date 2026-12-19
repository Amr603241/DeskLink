<div align="center">

<img src="docs/images/banner.jpg" alt="DeskLink Banner" width="100%" />

# DeskLink

**تطبيق تحكم عن بُعد سريع وآمن لنظام Windows بلغة Rust و WebRTC**  
*Fast, Secure, Zero-Config Remote Desktop for Windows built with Rust & WebRTC*

[![Rust](https://img.shields.io/badge/Rust-2021-orange?logo=rust)](https://www.rust-lang.org/)
[![Platform](https://img.shields.io/badge/Platform-Windows%2010%2F11-0078D6?logo=windows)](https://www.microsoft.com/windows)
[![Transport](https://img.shields.io/badge/Transport-WebRTC%20P2P%20%2B%20TURN-2EA043)](#معمارية-الاتصال)
[![License System](https://img.shields.io/badge/Licensing-Ed25519%20Signed-EF443B)](#نظام-الترخيص-ed25519)
[![Deploy](https://img.shields.io/badge/Deploy-Docker%20%2B%20Caddy%20%2B%20coturn-2496ED?logo=docker)](deploy/README.md)

</div>

---

## نظرة عامة

**DeskLink** هو بديل مفتوح المصدر وسريع لبرنامج AnyDesk، مبني بالكامل بلغة **Rust** في بنية Cargo Workspace نظيفة من 3 حزم (`common`، `server`، `client`).  
يعمل البرنامج كتطبيق سطح مكتب خفيف بدون نافذة أوامر (`windows_subsystem = "windows"`)، مع خادم إشارة مدمج وفتح تلقائي للمنافذ عبر **Windows Firewall** و **UPnP**، ودعم كامل للعمل عبر الإنترنت خلف الرواترات والجدران النارية عبر **WebRTC (STUN / TURN)**.

---

## الميزات الرئيسية

| الفئة | الميزات المتوفرة |
| :--- | :--- |
| **الاتصال والشبكة** | اتصال **WebRTC P2P** مباشر، دعم **STUN / TURN** (خلف 4G/5G والجدران النارية)، اكتشاف تلقائي لأجهزة الشبكة المحلية (**LAN Discovery**)، وفتح المنافذ تلقائياً (**Windows Firewall + UPnP IGD**). |
| **البث والتحكم** | التقاط شاشة فوري (`scrap`)، بث منخفض التأخير عبر WebRTC DataChannel، حقن الماوس والكيبورد (`enigo`)، وتبديل جودة البث (**Fast / Balanced / High Quality**) وأوضاع العرض (**Fit / 1:1**). |
| **الجلسات والواجهة** | واجهة عربية/إنجليزية بوضع فاتح وداكن مطابقة لتصميم AnyDesk، **جلسات متعددة بالتبويبات**، معالج تثبيت بنقرة واحدة مع اختصارات سطح المكتب وقائمة ابدأ. |
| **الأدوات والإنتاجية** | **نقل الملفات** بواجهة عمودين وشريط تقدم، **نقل الصوت** عن بُعد (`cpal`)، **مزامنة الحافظة** التلقائية، **الدردشة النصية**، **تسجيل الجلسات**، **اللوح الأبيض التفاعلي**، و**Wake-On-LAN**. |
| **الأمان والترخيص** | وصول غير مراقب بكلمة مرور (`SHA-256`)، **ملفات الصلاحيات** التفصيلية، قائمة التحكم بالوصول (**ACL / Whitelist**)، **وضع الخصوصية**، ونظام ترخيص موقّع رقمياً بـ **Ed25519**. |

---

## معمارية الاتصال

<div align="center">
<img src="docs/images/architecture.jpg" alt="DeskLink Connection Architecture" width="90%" />
</div>

1. **خادم الإشارة (`server`):** يربط الأجهزة عبر معرّف رقمي فريد من 9 أرقام ويمرر رسائل المصافحة (`SDP Offer/Answer` و `ICE Candidates`) فقط بدون تمرير بيانات الفيديو.
2. **قنوات WebRTC المنفصلة:**
   - قناة `video` (`unordered / max_retransmits = 0`) لبث الإطارات بأقل تأخير ممكن.
   - قناة `control` (`reliable / ordered`) لأحداث الماوس والكيبورد، نقل الملفات، الدردشة، الحافظة، وأوامر النظام.
3. **العمل الفوري على الشبكة المحلية والإنترنت:** يبدأ `DeskLink.exe` خادم إشارة مدمجاً على `0.0.0.0:9000` تلقائياً ويوجه الاتصال تلقائياً للأجهزة المكتشفة على الشبكة المحلية، أو عبر خادم VPS عام عند العمل من أي مكان في العالم.

---

## البناء والتشغيل محلياً

### المتطلبات
- **Rust** (إصدار 1.80 أو أحدث) + **Visual Studio Build Tools (MSVC)** على Windows.

### أوامر البناء والاختبار
```powershell
# تشغيل جميع اختبارات الوحدات والتكامل (20 اختباراً)
cargo test --workspace

# بناء النسخة النهائية (--release)
cargo build --workspace --release
```

بعد البناء ستجد الملفات التنفيذية في `target\release\`:
- **`DeskLink.exe`** — تطبيق سطح المكتب (Host & Viewer).
- **`keygen.exe`** — أداة توليد مفاتيح الترخيص بواجهة رسومية (ووضع سطر الأوامر).
- **`server.exe`** — خادم الإشارة المستقل للنشر على الخوادم.

---

## الاتصال من أي مكان (النشر على Linux VPS)

لجعل `DeskLink.exe` يتصل تلقائياً من أي مكان في العالم بدون إعدادات يدوية، يتضمن المشروع ملفات نشر جاهزة في مجلد [`deploy/`](deploy/README.md) تشغّل:
- **DeskLink Signaling Server** (`Dockerfile`)
- **coturn TURN/STUN Server** (لتجاوز NAT الصارم)
- **Caddy Reverse Proxy** (لإصدار شهادة SSL وتوفير `wss://` تلقائياً)

### 1. التشغيل على الخادم السحابي
```bash
cd deploy
cp .env.example .env
# عدّل DOMAIN و PUBLIC_IP و TURN_USER و TURN_PASS
chmod +x open-ports.sh && ./open-ports.sh
docker compose up -d --build
```

### 2. بناء `DeskLink.exe` مدمجاً فيه عنوان خادمك (Zero-Config)
```powershell
$env:DESKLINK_DEFAULT_SERVER = "wss://YOUR_DOMAIN"
cargo build -p client --release
```

---

## نظام الترخيص (Ed25519)

يعتمد **DeskLink** على توقيع رقمي غير متماثل (**Ed25519** عبر مكتبة `ring`):
- يضمّن العميل (`DeskLink.exe`) **المفتاح العام فقط** للتحقق من صحة التوقيع ومنع التزوير.
- يحتفظ مولّد المفاتيح (`keygen.exe`) بالمفتاح الخاص لتوقيع مفاتيح `DSK2.<PAYLOAD>.<SIG>` مع دعم:
  - الباقات: `Pro` و `Enterprise`
  - الصلاحية: تاريخ محدد (`YYYYMMDD`) أو **مدى الحياة**
  - قفل اختياري ببصمة الجهاز (`HW-XXXXXXXXXXXX`)

```powershell
# تشغيل الواجهة الرسومية لمولّد المفاتيح
.\target\release\keygen.exe

# أو عبر سطر الأوامر
.\target\release\keygen.exe --tier ent --holder "Company Name" --expires lifetime --devices 50
```

---

## هيكل المشروع

```text
DS/
├── common/          # بروتوكول الرسائل (SignalMessage, P2pControlMessage, InputEvent, DeviceId)
├── server/          # خادم الإشارة WebSocket (tokio + tokio-tungstenite) + اختبارات E2E
├── client/          # تطبيق سطح المكتب DeskLink.exe + مولّد المفاتيح keygen.exe
│   ├── assets/      # أيقونة التطبيق وموارد Windows
│   └── src/         # الواجهة، WebRTC، التقاط الشاشة، الصوت، التشفير، UPnP
├── deploy/          # Docker Compose + Caddy SSL + coturn TURN + سكربتات فتح المنافذ
├── Dockerfile       # بناء خادم الإشارة في صورة Linux خفيفة
└── PLAN.md          # الخطة الهندسية وحالة الميزات
```
