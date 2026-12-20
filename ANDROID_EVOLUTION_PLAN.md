# خطة التطوير وإصلاح التصميم لتطبيق أندرويد DeskLink (`ANDROID_EVOLUTION_PLAN.md`)

> **نطاق الفحص:** تدقيق عميق ومباشر لملفات [`mobile/pubspec.yaml`](mobile/pubspec.yaml)، [`mobile/lib/main.dart`](mobile/lib/main.dart)، [`server/static/mobile.html`](server/static/mobile.html)، و[`common/src/p2p.rs`](common/src/p2p.rs) مع مقارنة مسار البناء والنشر في [`.github/workflows/release.yml`](.github/workflows/release.yml).

---

## 1. تشريح الوضع الحالي لتطبيق الأندرويد (Current Architecture Map)

يتكون مسار الأندرويد حالياً من طبقتين متداخلتين:

1. **مشروع Flutter غير مكتمل ([`mobile/`](mobile/pubspec.yaml)):**
   - [`mobile/pubspec.yaml`](mobile/pubspec.yaml#L1-L15): يحتوي فقط على `webview_flutter: ^4.8.0` دون مجلد `android/` مُهيأ أو حزم أصلية (`shared_preferences`, `permission_handler`, `wakelock_plus`).
   - [`mobile/lib/main.dart`](mobile/lib/main.dart#L35-L131): شاشة بسيطة تعرض حقلاً ثابتاً (`http://192.168.1.10:9000` في السطر `L36`) وزر فتح `WebViewWidget` مع `AppBar` يحتوي على زرّين فقط (`refresh`, `close` في `L62-L76`).
2. **تطبيق WebRTC PWA المدمج ([`server/static/mobile.html`](server/static/mobile.html#L1-L778)):**
   - يُقدَّم من خادم الإشارة عبر HTTP، كما تم تضمينه محلياً داخل `DeskLink-android.apk` (`assets/index.html`) عبر غلاف Android Native (`MainActivity.java`) مبني بـ `aapt2` + `javac` + `d8` + `apksigner`.
   - يفتح 4 قنوات WebRTC DataChannel ([`mobile.html#L600-L608`](server/static/mobile.html#L600-L608)): `video` (غير مرتب `maxRetransmits: 0`)، `control` (مرتب)، `audio` (غير مرتب)، و`input` (مرتب).
   - يستقبل الفيديو كمقاطع ثنائية برأس 12 بايت ويجمعها في [`handleVideoChunk`](server/static/mobile.html#L635-L651) ثم يرسمها على `<canvas id="screenCanvas">`.

---

## 2. مشاكل التصميم وتجربة المستخدم والأخطاء المكتشفة (UI/UX & Technical Audit)

### أ. مشاكل التصميم والترجمة (UI/UX & Localization)
| الملف والسطر | المشكلة المؤكدة في الكود | الأثر على المستخدم |
| :--- | :--- | :--- |
| [`mobile.html#L345-L354`](server/static/mobile.html#L345-L354) | دالة `applyLang()` تترجم **7 عناصر فقط** في الشاشة الرئيسية، بينما تبقى تبويبات الإعدادات الـ 12 (`L141-L256`) وأزرار شريط الجلسة (`L265-L272`) والأدوات (`L280-L333`) باللغة العربية حتى عند اختيار `English`! | واجهة هجينة مشوهة عند التبديل إلى الإنجليزية، وانعكاس اتجاه العناصر دون ترجمة نصوصها. |
| [`mobile/lib/main.dart#L84`](mobile/lib/main.dart#L84) | فرض `Directionality(textDirection: TextDirection.rtl)` بشكل ثابت دون دعم اللغة الإنجليزية أو إعدادات النظام. | عدم احترام لغة الهاتف في نسخة Flutter. |
| [`mobile.html#L42-L54`](server/static/mobile.html#L42-L54) | بطاقات الأجهزة (`dev-card`) تستخدم تدرجاً لونياً فقط بارتفاع ثابت `112px`، وزر `⋮` (`L517-L526`) يقوم بتبديل المفضلة فوراً عند اللمس دون قائمة سياق (إعادة تسمية / حذف / تعديل). | تجربة أقل وضوحاً من بطاقات AnyDesk التي توفر قائمة خيارات واضحة ومعلومات آخر اتصال. |
| [`mobile.html#L143-L256`](server/static/mobile.html#L143-L256) | قائمة الإعدادات الجانبية (`side-menu` بعرض `340px`) تقسّم العرض إلى عمودين (`122px` للقائمة + `~200px` للمحتوى)؛ على شاشات الهواتف الضيقة (`360px`) يصبح عرض منطقة المحتوى ضيقاً جداً (`~190px`). | ازدحام في الحقول والأزرار داخل تبويبات الإعدادات على الهواتف الصغيرة. |

### ب. ثغرات اللمس والإيماءات ولوحة المفاتيح (Touch, Gestures & Keyboard)
| الملف والسطر | المشكلة المؤكدة في الكود | الأثر على المستخدم |
| :--- | :--- | :--- |
| [`mobile.html#L715-L730`](server/static/mobile.html#L715-L730) | معالجة اللمس تدعم **اللمس المباشر فقط** (`Direct Touch`: كل لمسة تقفز بالمؤشر وتنقر فوراً)، ولا يوجد **وضع لوحة التتبع (Touchpad / Relative Mode)** ولا **النقر المطوّل للزر الأيمن (Long-Press Right Click)**. | صعوبة شديدة في إصابة الأزرار والقوائم الصغيرة في Windows عبر شاشة هاتف 6 بوصة. |
| [`mobile.html#L75`](server/static/mobile.html#L75) و [`L715`](server/static/mobile.html#L715) | `#canvasBox` يضع `touch-action: none`؛ ولا يوجد دعم **التكبير بإصبعين (Pinch-to-Zoom)** أو **السحب بإصبعين للتمرير (2-Finger Scroll)** على مستوى الـ Canvas. | لا يستطيع المستخدم تقريب النصوص الصغيرة أو التمرير الطبيعي بسهولة داخل التطبيقات البعيدة. |
| [`mobile.html#L744-L750`](server/static/mobile.html#L744-L750) | `<input id="kbInput">` يلتقط فقط حدث `input` و4 مفاتيح (`Backspace`, `Enter`, `Tab`, `Escape`)؛ لا توجد مفاتيح الأسهم (`ArrowUp/Down/Left/Right`) ولا `F1..F12` ولا اختصارات سريعة (`Ctrl+C`, `Ctrl+V`, `Ctrl+Z`) كشريط فوق الكيبورد. | الكتابة والتحرير داخل Windows من الهاتف محدودان جداً. |
| [`mobile.html#L732-L734`](server/static/mobile.html#L732-L734) | زر `rightClickBtn` و`dblClickBtn` ينقران في منتصف الشاشة `(0.5, 0.5)` بدلاً من آخر موضع للمؤشر! | النقر الأيمن والمزدوج لا يعملان على العنصر الذي يقف عليه المستخدم. |

### ج. ثغرات الشبكة، الصوت، الصلاحيات، والتحديث (Protocol & Native Gaps)
| الملف والسطر | المشكلة المؤكدة في الكود | الأثر على المستخدم |
| :--- | :--- | :--- |
| [`mobile.html#L600`](server/static/mobile.html#L600) | `RTCPeerConnection` يضم فقط `stun:stun.l.google.com:19302` دون خوادم **TURN** أو مسار Tailscale تلقائي. | فشل الاتصال عند استخدام بيانات الهاتف 4G/5G أو الشبكات المقيدة بـ Symmetric NAT. |
| [`mobile.html#L604`](server/static/mobile.html#L604) | يتم إنشاء قناة `audio` (`pc.createDataChannel('audio', ...)`), لكن **لا يوجد أي معالج `onmessage`** لاستقبال الصوت أو تشغيله. | الصوت عن بُعد معطل تماماً في تطبيق الأندرويد. |
| [`mobile.html#L179-L207`](server/static/mobile.html#L179-L207) | عناصر الإعدادات (`qualSel`, `privModeChk`, `audioMuteChk`, `aliasInput`) لا ترسل أوامر `SetQuality` / `SetPrivacyMode` / `SetAudioMuted` ولا تُقرأ قيم `localStorage` عند بدء التشغيل. | تغييرات المستخدم داخل الإعدادات لا تؤثر فعلياً على الجلسة. |
| [`mobile.html#L228-L250`](server/static/mobile.html#L228-L250) | تبويبات `التسجيل` و`الطابعة` و`WOL` و`مفتاح الترخيص` تعرض نصوصاً وصفية فقط دون تنفيذ فعلي أو ربط بالخادم/المضيف. | توقع ميزات غير مفعلة عملياً. |
| [`mobile.html#L563-L578`](server/static/mobile.html#L563-L578) | حساب تجزئة كلمة مرور الوصول غير المراقب يستخدم `SHA-256` فقط (`desklink-unattended-v1:...`) بينما خزن الويندوز الحديث في `storage.rs` يستخدم **Argon2id**. | احتمال رفض كلمة مرور الوصول غير المراقب عند الاتصال من الهاتف بمضيف محدث. |
| [`mobile.html#L635-L651`](server/static/mobile.html#L635-L651) | `handleVideoChunk` لا يستخدم `requestAnimationFrame` ولا يسقط الإطارات القديمة إذا تأخر `createImageBitmap`؛ كما يُجمع ملفات التنزيل في مصفوفة بالذاكرة (`chunks.push`) قد تستهلك RAM عند تنزيل ملفات كبيرة. | ارتفاع استهلاك الذاكرة وتأخر الصورة على الهواتف المتوسطة. |
| `MainActivity.java` (تحديث APK) | استخدام `StrictMode.VmPolicy` مع `Uri.fromFile` لتثبيت التحديث قد يفشل على بعض أجهزة **Android 12–15** التي تفرض `FileProvider` (`content://`). | تعطل التثبيت التلقائي للتحديثات على الأجهزة الحديثة. |

---

## 3. تحليل الفجوة مع تجربة AnyDesk على أندرويد (Gap Analysis)

| الميزة | AnyDesk Android | DeskLink Android الحالي | الفجوة المطلوب سدها |
| :--- | :--- | :--- | :--- |
| **أوضاع المؤشر** | Touchpad + Direct Touch + تحريك سحب وإفلات | Direct Touch فقط | إضافة **Touchpad Mode** + Long-Press للنقر الأيمن + حفظ آخر إحداثيات `(lastX, lastY)` |
| **التكبير والتمرير** | Pinch-to-Zoom + 2-Finger Pan + 2-Finger Scroll | أزرار تمرير فقط + `max-width: 100%` | إضافة إيماءة **Pinch-to-Zoom** والتمرير بإصبعين مباشرة على الشاشة |
| **شريط الكيبورد** | شريط أدوات عائم فوق الكيبورد (`Ctrl`, `Alt`, `Win`, `F1-F12`, `Arrows`, `Copy/Paste`) | نافذة منفصلة تغطي الشاشة | شريط أفقي رفيع قابل للتمرير يظهر مع الكيبورد دون حجب الشاشة |
| **الاتصال التلقائي** | خادم عالمي تلقائي + اكتشاف LAN | اكتشاف LAN فقط، والخارجي يتطلب إدخال VPS في `☰` | تضمين خادم إشارة عام افتراضي (أو Relay/TURN) مع أولوية LAN تلقائية |
| **استقرار الجلسة** | خدمة خلفية (Foreground Service) لمنع قتل النظام للاتصال | `moveTaskToBack` + `FLAG_KEEP_SCREEN_ON` فقط | إضافة إشعار Foreground Service أثناء الجلسة النشطة |
| **الصوت والدردشة والحافظة** | صوت مباشر + دردشة + مزامنة حافظة | غياب الصوت والدردشة ومزامنة الحافظة | تفعيل قناة `audio` (Web Audio API) + نافذة الدردشة + مزامنة الحافظة |

---

## 4. خطة التطوير وإصلاح التصميم مرتبة بالأولوية

### الأولوية القصوى (`P0` — إصلاح الأعطال وتجربة الاستخدام الأساسية)
1. **إصلاح التعريب الكامل `RTL / LTR` (`i18n`) في [`mobile.html`](server/static/mobile.html):**
   - بناء قاموس ترجمة موحد (`I18N = { ar: {...}, en: {...} }`) يغطي **100%** من النصوص (الشاشة الرئيسية، الإعدادات الـ 12، شريط الجلسة، مراقب النظام، المستعرض، والرسائل).
   - تغيير تخطيط الإعدادات على الهواتف من عمودين ضيقين إلى قائمة تبويبات رئيسية تفتح صفحة التبويب بملء العرض (`Drill-down` مثل إعدادات أندرويد وAnyDesk) لإنهاء الازدحام على الشاشات الصغيرة.
2. **إصلاح موضع النقر الأيمن والمزدوج وإضافة وضع Touchpad + Pinch-to-Zoom:**
   - تتبع `lastPos = { x, y }` وإرسال النقر الأيمن والمزدوج في آخر موضع للمؤشر بدلاً من `(0.5, 0.5)`.
   - إضافة تبديل فوري في شريط الجلسة بين **وضع اللمس المباشر** و**وضع الفأرة (Touchpad)** + **Long-Press** للنقر الأيمن + **Pinch-to-Zoom** بإصبعين.
3. **الترقية الأمنية لتثبيت التحديثات (`FileProvider`):**
   - استبدال `Uri.fromFile` في تثبيت APK بـ `androidx.core.content.FileProvider` (أو `FileProvider` خفيف بدون تبعيات ثقيلة) لضمان عمل التحديث التلقائي على Android 11–15+.

### الأولوية العالية (`P1` — استقرار الاتصال والصوت والتكامل)
4. **دعم TURN / Relay التلقائي ومزامنة إعدادات الخادم:**
   - تمرير إعدادات `iceServers` (STUN + TURN) وحفظها، وربط حقل `DESKLINK_DEFAULT_SERVER` كخادم خارجي افتراضي احتياطي عند عدم وجود خادم LAN.
5. **تفعيل الصوت عن بُعد، الدردشة، ومزامنة الحافظة:**
   - معالجة `audioDc.onmessage` لتشغيل الصوت القادم من المضيف عبر `AudioContext`.
   - ربط `qualSel`, `privModeChk`, `audioMuteChk` بالأوامر الفعلية وتوحيد صيغة JSON مع [`common/src/p2p.rs`](common/src/p2p.rs).
   - إضافة لوحة الدردشة ومزامنة الحافظة ثنائية الاتجاه (`Android Clipboard <-> Host`).
6. **توافق التحقق من كلمة مرور الوصول غير المراقب:**
   - توحيد بروتوكول التحقق لكلمة المرور بين الهاتف و[`client/src/storage.rs`](client/src/storage.rs) (Challenge-Response أو Argon2id WASM/Native).

### الأولوية المتوسطة (`P2` — الاحترافية البصرية والأداء)
7. **شريط أدوات عائم مدمج مثل AnyDesk Mobile:**
   - استبدال الشريط العلوي الثابت بزر عائم (Floating Action Pie / Pill) قابل للسحب على حافة الشاشة ينبثق منه: (الكيبورد، وضع Touchpad، التدوير، الملفات، النظام، السبورة، قطع الاتصال) لتحرير **100% من مساحة الشاشة**.
8. **شريط مفاتيح سريعة فوق الكيبورد:**
   - شريط أفقي رفيع عند فتح الكيبورد يضم: `Ctrl`, `Alt`, `Win`, `Esc`, `Tab`, `Del`, الأسهم الأربعة، و`F1–F12`.
9. **تحسين خط أنابيب الفيديو (`Backpressure`):**
   - تجنب تكديس `createImageBitmap` باستخدام علم `decoding` وإسقاط الإطارات الوسطية عند بطء المعالجة.

### الأولوية التحسينية (`P3` — التطوير المستقبلي والهيكلة)
10. **Foreground Service على أندرويد:** إبقاء الاتصال حياً في الخلفية مع إشعار مستمر يحمل زر «قطع الاتصال».
11. **حسم مسار البناء (`Native Android / WebRTC` مقابل `Flutter`):**
    - إما إكمال [`mobile/`](mobile/pubspec.yaml) بمجلد `android/` رسمي وأيقونات و`Gradle` وتحديث [`.github/workflows/release.yml`](.github/workflows/release.yml)، أو اعتماد المشروع الأصلي (Gradle + Android SDK + `mobile.html`) كمصدر رسمي داخل المستودع بدلاً من بقائه خارج التتبع في `scratch/`.

---

## 5. خارطة الطريق التنفيذية (Phased Execution Roadmap)

| المرحلة | الهدف الرئيسي | المخرجات المتوقعة |
| :--- | :--- | :--- |
| **المرحلة A (إصلاح التصميم واللمس `P0`)** | تجربة بصرية ولمسية تضاهي AnyDesk | تعريب كامل `100%` `RTL/LTR` • إصلاح الإعدادات بنمط Drill-down • وضع **Touchpad + Pinch-to-Zoom + Long-Press** • إصلاح النقر الأيمن/المزدوج |
| **المرحلة B (الشبكة والصوت والتكامل `P1`)** | عمل كل ميزات الويندوز فعلياً من الهاتف | تفعيل **TURN** للاتصال من 4G/5G • تشغيل **الصوت** والدردشة والحافظة • ربط الجودة والخصوصية والوصول غير المراقب |
| **المرحلة C (الأداء والزر العائم `P2`)** | ملء الشاشة واحترافية الجلسة | زر دائري عائم قابل للسحب (Floating Menu) • شريط مفاتيح فوق الكيبورد • تحسين فك ترميز الفيديو |
| **المرحلة D (هيكلة المشروع والـ CI `P3`)** | استدامة البناء والتحديث التلقائي | إدراج مشروع أندرويد رسمياً في المستودع • `FileProvider` آمن للتحديث التلقائي • Foreground Service |
