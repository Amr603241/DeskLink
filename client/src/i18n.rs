use crate::arabic::{ar, tr};

/// Returns `true` when the active UI language is right-to-left (Arabic).
#[allow(dead_code)]
#[inline]
pub fn is_rtl(lang: &str) -> bool {
    lang != "en"
}

/// Convenience helper: shapes Arabic text when `lang == "ar"`, or returns `en_text` as-is.
#[inline]
pub fn t(lang: &str, ar_text: &str, en_text: &str) -> String {
    tr(lang, ar_text, en_text)
}

/// Central translation table `(key, arabic, english)` for all UI surfaces.
pub const TRANSLATIONS: &[(&str, &str, &str)] = &[
    // Top Chrome & Tabs
    ("new_session", "جلسة جديدة", "New Session"),
    ("settings", "الإعدادات", "Settings"),
    ("theme_light", "فاتح", "Light"),
    ("theme_dark", "داكن", "Dark"),
    ("compact_mode", "الوضع المصغر", "Compact Mode"),
    ("connect", "اتصال", "Connect"),
    ("smart_connect", "اتصال ذكي", "Smart Connect"),
    ("connect_hint", "أدخل معرف الجهاز (9 أرقام) أو رابط دعوة DeskLink...", "Enter remote ID (9 digits) or DeskLink invite link..."),
    ("connect_pw_tip", "اتصال بكلمة مرور الوصول غير المراقب", "Connect with unattended access password"),
    ("srv_ready", "متصل وجاهز", "Connected & Ready"),
    ("srv_connecting", "جاري الاتصال بالخادم...", "Connecting to server..."),
    ("srv_disconnected", "غير متصل بالخادم", "Disconnected from server"),

    // Home & Address Book
    ("your_address", "عنوان جهازك", "Your Address"),
    ("invite", "دعوة", "Invite"),
    ("security", "الأمان", "Security"),
    ("filter_all", "الكل", "All"),
    ("filter_favorites", "المفضلة", "Favorites"),
    ("filter_recent", "الجلسات الأخيرة", "Recent Sessions"),
    ("filter_discovered", "الأجهزة المكتشفة", "Discovered"),
    ("search_sessions", "بحث في الجلسات...", "Search sessions..."),
    ("export_audit_csv", "تصدير سجل الجلسات (CSV)", "Export Session Log (CSV)"),
    ("address_book_title", "دفتر العناوين والأجهزة المفضلة", "Address Book & Favorites"),
    ("add_device", "+ إضافة جهاز", "+ Add Device"),
    ("edit", "تعديل", "Edit"),
    ("delete", "حذف", "Delete"),
    ("save", "حفظ", "Save"),
    ("cancel", "إلغاء", "Cancel"),

    // Settings Sidebar (12 sections)
    ("sec_ui", "واجهة المستخدم", "User Interface"),
    ("sec_security", "الأمان", "Security"),
    ("sec_privacy", "الخصوصية", "Privacy"),
    ("sec_display", "العرض", "Display"),
    ("sec_audio", "الصوت", "Audio"),
    ("sec_connection", "الاتصال", "Connection"),
    ("sec_file_transfer", "نقل الملفات", "File Transfer"),
    ("sec_recording", "التسجيل", "Recording"),
    ("sec_printer", "الطابعة", "Printer"),
    ("sec_wol", "التشغيل عبر الشبكة", "Wake-On-LAN"),
    ("sec_license", "مفتاح الترخيص", "License Key"),
    ("sec_about", "حول البرنامج", "About DeskLink"),
    ("save_settings", "حفظ الإعدادات", "Save Settings"),
    ("enable_all", "تفعيل جميع الخيارات", "Enable All Options"),
    ("auto_lock_disconnect", "قفل شاشة المضيف تلقائياً عند انتهاء الجلسة", "Auto-lock host screen on disconnect"),

    // Session Toolbar & Features
    ("disconnect", "قطع الاتصال", "Disconnect"),
    ("tab_display", "العرض", "Display"),
    ("tab_control", "التحكم", "Control"),
    ("tab_tools", "الأدوات", "Tools"),
    ("tab_permissions", "الصلاحيات", "Permissions"),
    ("privacy_blackout", "تعتيم الشاشة", "Privacy Mode"),
    ("annotation_pen", "قلم الشرح", "Annotate"),
    ("annotation_stop", "إيقاف الشرح", "Stop Annotate"),
    ("resources_bar", "الموارد", "Resources"),
    ("system_monitor", "النظام", "System"),
    ("record", "تسجيل", "Record"),
    ("stop_record", "إيقاف التسجيل", "Stop Recording"),
    ("chat", "الدردشة", "Chat"),
    ("clipboard_history", "مزامنة وسجل الحافظة", "Clipboard & History"),
    ("laser_pointer", "ليزر", "Laser"),
    ("freehand", "قلم حر", "Freehand"),
    ("arrow", "سهم", "Arrow"),
    ("rectangle", "مستطيل", "Rectangle"),
    ("clear_all", "مسح الكل", "Clear All"),
];

/// Looks up a localization key and returns localized text (shaped with `ar()` for Arabic).
#[allow(dead_code)]
pub fn l(lang: &str, key: &str) -> String {
    for &(k, ar_s, en_s) in TRANSLATIONS {
        if k == key {
            return if lang == "en" {
                en_s.to_string()
            } else {
                ar(ar_s)
            };
        }
    }
    key.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn all_translation_keys_are_unique_and_non_empty() {
        let mut seen = HashSet::new();
        for &(k, ar_s, en_s) in TRANSLATIONS {
            assert!(seen.insert(k), "duplicate i18n key: {k}");
            assert!(!ar_s.trim().is_empty(), "empty Arabic for {k}");
            assert!(!en_s.trim().is_empty(), "empty English for {k}");
            assert_eq!(l("en", k), en_s);
            assert!(!l("ar", k).is_empty());
        }
    }
}
