# خطة التطوير والتحسين الشاملة لمشروع DeskLink (`DEVELOPMENT_PLAN.md`)

> **نطاق الفحص:** فحص معماري ومصدري شامل لجميع حزم المشروع (`common/`, `server/`, `client/`, `mobile/`, و`.github/workflows/release.yml`) وفق قواعد `rust-skills`، دون تعديل أي ملف برمجي قائم.

---

## 1. نظرة عامة على البنية الحالية (Current Architecture Map)

يتكون المشروع من مساحة عمل Rust (`Cargo.toml`) تضم 3 حزم رئيسية، بالإضافة إلى تطبيق هاتف Flutter في `mobile/`:

| الحزمة / المجلد | الدور الرئيسي | الملفات الأكبر حجماً |
| :--- | :--- | :--- |
| **`common/`** | أنواع البروتوكول المشتركة: `DeviceId` (`lib.rs`), أحداث الإدخال (`input.rs`), رسائل WebSocket (`signal.rs`), رسائل التحكم P2P (`p2p.rs`). | `signal.rs` (289 سطراً)، `p2p.rs` (179 سطراً)، `lib.rs` (96 سطراً)، `input.rs` (89 سطراً). |
| **`server/`** | خادم الإشارة WebSocket (`handler.rs`, `state.rs`, `lib.rs`, `main.rs`) + خدمة واجهة الهاتف `mobile.html` عبر HTTP GET. | `handler.rs` (271 سطراً)، `state.rs` (221 سطراً)، `main.rs` (36 سطراً)، `lib.rs` (22 سطراً). |
| **`client/`** | تطبيق سطح المكتب `DeskLink` (`eframe`/`egui` + `webrtc` + `scrap` + `cpal` + Win32 `SendInput`) + أداة `keygen`. | `app.rs` (5,312 سطراً)، `bridge.rs` (2,619 سطراً)، `settings_ui.rs` (1,089 سطراً)، `input_inject.rs` (595 سطراً). |
| **`mobile/`** | غلاف Flutter (`pubspec.yaml`, `lib/main.dart`) يفتح واجهة `server/static/mobile.html` داخل `WebViewWidget`. | `lib/main.dart` (~105 أسطر). |

### تدفق البيانات (Data Flow)
1. **الإشارة (Signaling):** يتصل العميل بالخادم المدمج (`bridge.rs:328` على `0.0.0.0:9000`) أو خادم خارجي عبر `SignalMessage::Register` (مع `lan_ip`, `tailscale_ip`, `tailscale_dns` في `signal.rs:88-98`).
2. **اختيار المسار الذكي (`net_auto.rs`):** عند `UiCommand::SmartConnect` (`bridge.rs:770`) يستعلم العميل عبر `QueryPeer` ثم يختار `LAN -> Tailscale -> WebRTC P2P -> Relay`.
3. **الوسائط والتحكم (P2P DataChannels في `webrtc_peer.rs:73-103`):**
   - `video` (`ordered: false, max_retransmits: 0`): يلتقط الشاشة في `capture.rs` (JPEG) ويرسلها مقسمة إلى 32 KiB.
   - `input` (`ordered: true`): لأحداث الماوس ولوحة المفاتيح (`input_inject.rs`).
   - `control` (`ordered: true`): لنقل الملفات، مراقب النظام (`sys_info.rs`)، السبورة والليزر، الدردشة، وأوامر النظام.
   - `audio` (`ordered: false, max_retransmits: 0`): لبث الصوت عبر `cpal` (`audio.rs`).

---

## 2. المشاكل والاختناقات والثغرات المكتشفة فعلياً

### أ. ثغرات أمنية وصلاحيات (Security)
1. **تعداد الأجهزة والعناوين بدون تسجيل مسبق (`server/src/handler.rs:171-196`):**
   - رسالتا `SignalMessage::DiscoverPeers` و`SignalMessage::QueryPeer { target }` تُعالجان قبل التحقق من `registered.as_ref()` (الذي لا يُفحص إلا في ذراع `other =>` عند السطر `199`). يمكن لأي متصل مجهول استخراج قائمة المعرفات النشطة وعناوين `lan_ip` و`tailscale_ip` و`tailscale_dns`.
2. **غياب الحماية من التخمين (Brute-Force) على كلمة مرور الوصول غير المراقب (`client/src/bridge.rs:1030-1052`):**
   - يتم التحقق من `password_hash` بمقارنة نصية مباشرة دون عدّاد محاولات فاشلة أو تأخير/حظر مؤقت (Rate Limiting)، كما تُخزّن كلمة المرور بتجزئة `SHA-256` غير مملّحة (`ClientStorage::hash_password` في `storage.rs`) بدلاً من `Argon2id` أو `PBKDF2` مع Salt.
3. **منح `FullAccess` تلقائياً عند الدخول غير المراقب (`client/src/bridge.rs:1032-1035`):**
   - عند نجاح `password_hash`، يفرض الكود `PermissionProfile::FullAccess` مباشرة بدلاً من احترام ملف الصلاحيات المحفوظ في إعدادات المضيف (`storage.default_permissions`).
4. **غياب حدود الاتصال ومعدل الرسائل في الخادم (`server/src/lib.rs:10-21`, `server/src/state.rs:41-90`):**
   - `run_server` يقبل اتصالات TCP غير محدودة دون سقف اتصالات لكل IP أو حد لحجم إطارات WebSocket.
5. **تعطل `crypto.subtle` في `mobile.html` على HTTP غير المحلي (`server/static/mobile.html:92-95`):**
   - الدالة `sha256Hex` تعتمد على `crypto.subtle.digest` الذي تحجبه متصفحات iOS Safari وAndroid Chrome على روابط `http://<LAN_IP>:9000` غير المشفرة (Secure Context مطلوب)، مما يفشل الاتصال بكلمة مرور من الهاتف على الشبكة المحلية.

### ب. تضخم الملفات وديون تقنية (`rust-skills`: `api-`, `pat-`, `lint-`)
1. **ملفات عملاقة (God Files):**
   - `client/src/app.rs` (**5,312 سطراً**) يجمع إدارة الحالة، الثيم، الشبكة، دفتر العناوين، سجل التدقيق، لوحة الجلسة، الرسم، وإدارة النوافذ المنبثقة.
   - `client/src/bridge.rs` (**2,619 سطراً**) يجمع خيط Tokio، الخادم المدمج، حلقة الإشارة، WebRTC، نقل الملفات، والصوت/الفيديو.
2. **اعتمادية غير مستخدمة وتحذيرات المصرّف (`client/Cargo.toml:27`):**
   - `enigo = "0.2"` ما زالت موجودة في `client/Cargo.toml:27` وتُنتج تحذير `unused dependency` في كل بناء، بينما الحقن الفعلي على Windows يعتمد على Win32 `SendInput` في `input_inject.rs`.
   - وجود **14 تحذيراً** في `client` أبرزها: دوال ومتغيرات غير مستخدمة (`save_local_screenshot` في `app.rs:1072`, `UiCommand::RequestSession` و`SaveScreenshot` في `bridge.rs:97,126`, `is_rtl` في `i18n.rs:5`, `SettingsSection::label` في `settings_ui.rs:88`, `NetworkStatus::port` في `port_forward.rs:11`, و`SystemTime`/`UNIX_EPOCH` في `app.rs:39`).

### ج. الأداء والوسائط (`perf-`, `mem-`)
1. **بث JPEG متكرر بدلاً من ترميز فيديو تفاضلي/عتادي (`client/src/capture.rs:85-115`):**
   - كل إطار يُحوّل على المعالج بنسخ بكسل-تلو-بكسل (`Nearest-Neighbor`) ثم يُضغط بـ `JpegEncoder` كاملاً حتى لو لم تتغير الشاشة، مما يستهلك عرض نطاق وCPU أعلى من ترميز H.264/VP8 أو كشف المناطق المتغيرة (Dirty Rects).
2. **تسجيل جلسة بصيغة `.mjpeg` خام (`client/src/recorder.rs:6-38`):**
   - يحفظ إطارات JPEG متتالية بدون ترويسة زمنية (Timestamps) أو مسار صوتي، مما يمنع تقديم/ترجيع الفيديو بدقة في المشغلات القياسية.

### د. التزامن و`unsafe` ومعالجة الأخطاء (`unsafe-safety-comment`, `err-no-unwrap-prod`)
1. **غياب تعليقات `// SAFETY:` فوق كتل `unsafe`:**
   - في `client/src/input_inject.rs:117,129`، `client/src/sys_info.rs:166,189,221,243`، و`client/src/wallpaper.rs:32,42,66` لا توجد تعليقات `// SAFETY:` تشرح تحقق الشروط المسبقة للـ FFI.
2. **إسقاط الأخطاء بصمت (`let _ = ...`):**
   - في عدة مواضع في `bridge.rs` و`app.rs` يتم تجاهل أخطاء إرسال WebSocket وقنوات `mpsc` دون تسجيل `tracing::warn!`.
3. **حظر خيط الـ blocking لمدة 120ms في أول قراءة للمعالج (`client/src/sys_info.rs:175`):**
   - `sample_cpu_percent` يستخدم `std::sync::Mutex` عام وينام `120ms` في أول استدعاء لقياس الفرق الزمني.

---

## 3. خطة التحسين وإعادة الهيكلة (Refactoring & Quality)

| الأولوية | البند | السبب والموقع | الأثر المتوقع |
| :---: | :--- | :--- | :--- |
| **P0** | إغلاق `DiscoverPeers` و`QueryPeer` لغير المسجلين | `server/src/handler.rs:171-196` | منع تعداد الأجهزة وعناوين الشبكة من جهات غير مصادقة |
| **P0** | إضافة Rate Limiting وحماية Brute-Force على `ConnectRequest` | `client/src/bridge.rs:1030-1052` و`server/src/handler.rs` | حماية الوصول غير المراقب من التخمين الآلي |
| **P0** | استبدال `SHA-256` غير المملّح بـ `Argon2id` + احترام `default_permissions` | `client/src/storage.rs` و`bridge.rs:1033` | تأمين كلمات المرور وتطبيق صلاحيات المضيف الفعلية |
| **P0** | توفير بديل `sha256` في JS داخل `mobile.html` لروابط HTTP | `server/static/mobile.html:92-95` | عمل كلمة مرور الوصول غير المراقب من الهاتف على LAN |
| **P1** | تقسيم `app.rs` (5,312 سطراً) إلى وحدات (`ui/home.rs`, `ui/session.rs`, `ui/modals.rs`, `ui/theme.rs`) | `client/src/app.rs` | تسريع التطوير وتقليل تعارضات التعديل وسهولة الصيانة |
| **P1** | تقسيم `bridge.rs` (2,619 سطراً) إلى (`signaling.rs`, `host_media.rs`, `viewer_media.rs`, `file_transfer.rs`) | `client/src/bridge.rs` | فصل المسؤوليات وتسهيل اختبار كل طبقة بمعزل |
| **P1** | تصفير جميع تحذيرات المصرّف وإزالة `enigo` غير المستخدمة | `client/Cargo.toml:27` و14 تحذيراً في `client/src/` | كود نظيف خالٍ من التحذيرات (`cargo clippy -- -D warnings`) |
| **P2** | إضافة تعليقات `// SAFETY:` لجميع كتل `unsafe` Win32 | `input_inject.rs`, `sys_info.rs`, `wallpaper.rs` | التوافق الكامل مع معايير `rust-skills` (`unsafe-safety-comment`) |
| **P2** | استبدال `let _ =` في القنوات والشبكة بتسجيل `tracing::warn!` | `bridge.rs` و`app.rs` | كشف الأعطال الصامتة في الإنتاج بسرعة |
| **P3** | توحيد قياس زمن الاستجابة (`Ping/Pong` الفعلي) لملء `ping_ms` في الـ HUD | `app.rs` (`SessionTabState::ping_ms`) | عرض قيمة Ping حقيقية بالملي ثانية في شارة الاتصال |

---

## 4. مقترحات الميزات الجديدة (New Features Roadmap)

1. **ترميز H.264 / VP8 عتادي وكشف المناطق المتغيرة (Dirty Rects):**
   - تقليل استهلاك الشبكة بنسبة 60%–80% وتحسين السلاسة إلى 30–60 FPS حقيقية على الاتصالات البطيئة.
2. **سحب وإفلات الملفات مباشرةً (Drag & Drop File Transfer):**
   - إسقاط الملفات من سطح المكتب المحلي مباشرة فوق نافذة الجلسة لرفعها فوراً إلى سطح مكتب المضيف.
3. **الدردشة الصوتية ثنائية الاتجاه (Two-Way Voice Call):**
   - تفعيل ميكروفون المتحكم للتحدث مباشرة مع العميل أثناء جلسات الدعم الفني (إلى جانب صوت النظام).
4. **مزامنة المخطط/الصور في الحافظة (Image Clipboard Sync):**
   - نقل لقطات الشاشة والصور المنسوخة في الحافظة بين الجهازين وليس النصوص فقط.
5. **تصدير التسجيل بصيغة MP4 قياسية مع الصوت:**
   - ترقية `recorder.rs` لدمج الصوت والفيديو في حاوية MP4/WebM قابلة للتقديم والترجيع في أي مشغل.
6. **تعدد الشاشات المتزامن (Multi-Monitor Pip / Tabs):**
   - عرض شاشتي المضيف جنباً إلى جنب أو في نافذتين مستقلتين للمتحكم بدلاً من التبديل الدوري فقط.

---

## 5. خطة الاختبارات والأداء والتشغيل (Testing, Performance & CI/CD)

1. **فجوات الاختبارات الحالية:**
   - لا توجد اختبارات وحدة لكل من `capture.rs` (التقليص والتحجيم)، `recorder.rs`، `port_forward.rs`، واختبار HTTP PWA في `server/src/handler.rs:17-31`.
   - **المطلوب:** إضافة اختبارات تكامل لـ `server` تتحقق من رفض `QueryPeer`/`DiscoverPeers` قبل `Register`، وخدمة `GET /` للـ PWA، واختبارات `clippy` و`fmt` في CI.
2. **تحسينات الأداء والذاكرة:**
   - تفادي إعادة تخصيص `Vec<u8>` في `capture.rs` واستخدام مقارنة إطارات سريعة (Frame Diff / Hash) لتخطي إرسال الإطارات الساكنة تماماً عند ثبات الشاشة.
   - إضافة ملف تعريف `[profile.release]` في `Cargo.toml` (`lto = "thin"`, `codegen-units = 1`, `strip = true`) لتقليل حجم `DeskLink.exe` وتسريع الأداء.
3. **ملاحظات CI/CD (`.github/workflows/release.yml`):**
   - إضافة Workflow مستقل للـ PRs يشغّل `cargo fmt --check`, `cargo clippy --workspace -- -D warnings`, و`cargo test --workspace`.
   - إزالة `continue-on-error: true` تدريجياً عن `build-android-flutter` بعد تثبيت نسخة Flutter وإضافة فحص تحقق لمخرجات الأندرويد.

---

## 6. خارطة طريق زمنية على مراحل (Phased Execution Roadmap)

```mermaid
flowchart LR
    P1["المرحلة 1: الأمان والنظافة (P0-P1)"] --> P2["المرحلة 2: إعادة الهيكلة وتقليص الملفات"]
    P2 --> P3["المرحلة 3: الأداء والفيديو (Dirty Rects / H.264)"]
    P3 --> P4["المرحلة 4: الميزات المتقدمة وCI/CD"]
```

- **المرحلة 1 — الأمان وإزالة الديون الحرجة (أسبوع 1):**
  - إغلاق `DiscoverPeers`/`QueryPeer` لغير المسجلين، إضافة Rate Limiting، ترقية كلمة المرور غير المراقبة إلى `Argon2id` مع احترام `default_permissions`، إصلاح `sha256` في `mobile.html`، وإزالة التحذيرات الـ 14 و`enigo`.
- **المرحلة 2 — إعادة الهيكلة الهندسية (أسبوع 2):**
  - تفكيك `app.rs` و`bridge.rs` إلى وحدات صغيرة متخصصة، إضافة `// SAFETY:`، وتفعيل قياس `Ping ms` الفعلي في شارة HUD.
- **المرحلة 3 — قفزة الأداء والوسائط (أسبوع 3–4):**
  - كشف الإطارات الثابتة/المتغيرة في `capture.rs`، إضافة `[profile.release]` في `Cargo.toml`، وترقية المسجل في `recorder.rs` إلى حاوية زمنية.
- **المرحلة 4 — الميزات التنافسية والاختبارات الشاملة (أسبوع 5–6):**
  - السحب والإفلات للملفات، مزامنة صور الحافظة، الصوت ثنائي الاتجاه، ورفع تغطية الاختبارات مع CI للتحقق التلقائي قبل كل Release.
