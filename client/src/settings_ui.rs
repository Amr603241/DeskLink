use crate::arabic::ar;
use crate::i18n::{l, t};
use crate::bridge::{ServerStatus, UiCommand};
use crate::license::{
    current_yyyymmdd, hardware_fingerprint, verify_license_key, LicenseTier,
};
use crate::port_forward::NetworkStatus;
use crate::storage::{
    build_wol_magic_packet, send_wol_magic_packet, ClientStorage, InteractiveAccessPolicy,
    WolDevice,
};
use crate::webrtc_peer::IceConfig;
use common::{DeviceId, PermissionProfile, SessionPermissions, StreamQuality};
use eframe::egui;
use tokio::sync::mpsc as tokio_mpsc;

const ANYDESK_RED: egui::Color32 = egui::Color32::from_rgb(239, 68, 59);
const STATUS_GREEN: egui::Color32 = egui::Color32::from_rgb(46, 204, 113);

fn settings_card(ui: &egui::Ui) -> egui::Frame {
    let fill = if ui.visuals().dark_mode {
        egui::Color32::from_rgb(34, 36, 42)
    } else {
        egui::Color32::WHITE
    };
    let stroke = if ui.visuals().dark_mode {
        egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(56, 60, 70))
    } else {
        egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(220, 222, 228))
    };
    egui::Frame::none()
        .fill(fill)
        .stroke(stroke)
        .rounding(egui::Rounding::same(4.0))
        .inner_margin(egui::Margin::same(14.0))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsSection {
    UserInterface,
    Security,
    Privacy,
    Display,
    Audio,
    Connection,
    FileTransfer,
    Recording,
    Printer,
    WakeOnLan,
    LicenseKey,
    About,
}

impl SettingsSection {
    pub const ALL: [SettingsSection; 12] = [
        SettingsSection::UserInterface,
        SettingsSection::Security,
        SettingsSection::Privacy,
        SettingsSection::Display,
        SettingsSection::Audio,
        SettingsSection::Connection,
        SettingsSection::FileTransfer,
        SettingsSection::Recording,
        SettingsSection::Printer,
        SettingsSection::WakeOnLan,
        SettingsSection::LicenseKey,
        SettingsSection::About,
    ];

    pub fn label_for(self, lang: &str) -> String {
        let key = match self {
            SettingsSection::UserInterface => "sec_ui",
            SettingsSection::Security => "sec_security",
            SettingsSection::Privacy => "sec_privacy",
            SettingsSection::Display => "sec_display",
            SettingsSection::Audio => "sec_audio",
            SettingsSection::Connection => "sec_connection",
            SettingsSection::FileTransfer => "sec_file_transfer",
            SettingsSection::Recording => "sec_recording",
            SettingsSection::Printer => "sec_printer",
            SettingsSection::WakeOnLan => "sec_wol",
            SettingsSection::LicenseKey => "sec_license",
            SettingsSection::About => "sec_about",
        };
        l(lang, key)
    }
}

pub struct SettingsViewContext<'a> {
    pub storage: &'a mut ClientStorage,
    pub selected: &'a mut SettingsSection,
    pub device_alias_input: &'a mut String,
    pub new_unattended_pw: &'a mut String,
    pub acl_input: &'a mut String,
    pub wol_name_input: &'a mut String,
    pub cached_printers: &'a mut Vec<String>,
    pub cached_audio_devices: &'a mut Vec<String>,
    pub license_feedback: &'a mut Option<(bool, String)>,
    pub wol_feedback: &'a mut Option<(bool, String)>,
    pub server_status: &'a ServerStatus,
    pub network_status: &'a NetworkStatus,
    pub status_banner: &'a mut Option<String>,
    pub cmd_tx: &'a tokio_mpsc::UnboundedSender<UiCommand>,
    pub apply_theme: &'a dyn Fn(&egui::Context, bool),
}

pub fn render_settings_tab(ui: &mut egui::Ui, ctx: &egui::Context, sv: SettingsViewContext<'_>) {
    let sidebar_bg = if sv.storage.dark_mode {
        egui::Color32::from_rgb(30, 32, 38)
    } else {
        egui::Color32::from_rgb(242, 243, 247)
    };

    egui::SidePanel::left("anydesk_settings_sidebar")
        .resizable(false)
        .exact_width(210.0)
        .frame(
            egui::Frame::none()
                .fill(sidebar_bg)
                .inner_margin(egui::Margin::same(10.0)),
        )
        .show_inside(ui, |ui| {
            let lang = sv.storage.language.as_str();
            ui.strong(egui::RichText::new(l(lang, "settings")).size(16.0));
            ui.add_space(8.0);
            egui::ScrollArea::vertical().show(ui, |ui| {
                for sec in SettingsSection::ALL {
                    let active = *sv.selected == sec;
                    let fill = if active {
                        ANYDESK_RED
                    } else {
                        egui::Color32::TRANSPARENT
                    };
                    let fg = if active {
                        egui::Color32::WHITE
                    } else if sv.storage.dark_mode {
                        egui::Color32::from_rgb(220, 222, 230)
                    } else {
                        egui::Color32::from_rgb(45, 48, 56)
                    };
                    let btn = egui::Button::new(egui::RichText::new(sec.label_for(lang)).color(fg))
                        .fill(fill)
                        .rounding(egui::Rounding::same(6.0))
                        .min_size(egui::vec2(188.0, 30.0));
                    if ui.add(btn).clicked() {
                        *sv.selected = sec;
                        if sec == SettingsSection::Printer && sv.cached_printers.is_empty() {
                            let _ = sv.cmd_tx.send(UiCommand::RefreshPrinters);
                        } else if sec == SettingsSection::Audio && sv.cached_audio_devices.is_empty()
                        {
                            let _ = sv.cmd_tx.send(UiCommand::RefreshAudioDevices);
                        }
                    }
                    ui.add_space(2.0);
                }
            });
        });

    egui::CentralPanel::default().show_inside(ui, |ui| {
        let lang = sv.storage.language.as_str();
        ui.heading(
            egui::RichText::new(sv.selected.label_for(lang))
                .color(ANYDESK_RED)
                .size(20.0),
        );
        ui.separator();
        ui.add_space(8.0);

        egui::ScrollArea::vertical()
            .max_height(ui.available_height() - 48.0)
            .show(ui, |ui| match *sv.selected {
                SettingsSection::UserInterface => {
                    ui.horizontal(|ui| {
                        ui.label(ar("اللغة:"));
                        if ui
                            .selectable_label(sv.storage.language == "ar", ar("العربية"))
                            .clicked()
                        {
                            sv.storage.language = "ar".into();
                        }
                        if ui
                            .selectable_label(sv.storage.language == "en", "English")
                            .clicked()
                        {
                            sv.storage.language = "en".into();
                        }
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(ar("المظهر:"));
                        if ui
                            .selectable_label(!sv.storage.dark_mode, ar("الوضع الفاتح"))
                            .clicked()
                        {
                            sv.storage.dark_mode = false;
                            (sv.apply_theme)(ctx, false);
                        }
                        if ui
                            .selectable_label(sv.storage.dark_mode, ar("الوضع الداكن"))
                            .clicked()
                        {
                            sv.storage.dark_mode = true;
                            (sv.apply_theme)(ctx, true);
                        }
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(ar("الاسم المستعار للجهاز:"));
                        ui.text_edit_singleline(sv.device_alias_input);
                    });
                    ui.add_space(6.0);
                    ui.checkbox(
                        &mut sv.storage.show_thumbnails,
                        ar("إظهار بطاقات وصور الجلسات المصغرة"),
                    );
                    ui.checkbox(
                        &mut sv.storage.auto_start,
                        ar("التشغيل التلقائي مع بدء نظام Windows"),
                    );
                }

                SettingsSection::Security => {
                    egui::Frame::group(ui.style()).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.strong(ar("الوصول التفاعلي"));
                        ui.add_space(4.0);
                        ui.radio_value(
                            &mut sv.storage.interactive_access,
                            InteractiveAccessPolicy::AlwaysShow,
                            ar("إظهار طلبات الاتصال الواردة دائماً"),
                        );
                        ui.radio_value(
                            &mut sv.storage.interactive_access,
                            InteractiveAccessPolicy::OnlyWhenWindowOpen,
                            ar("إظهار طلبات الاتصال فقط عند فتح نافذة DeskLink"),
                        );
                        ui.radio_value(
                            &mut sv.storage.interactive_access,
                            InteractiveAccessPolicy::NeverShow,
                            ar("عدم إظهار طلبات الاتصال الواردة أبداً"),
                        );
                    });

                    ui.add_space(8.0);
                    egui::Frame::group(ui.style()).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.strong(ar("الوصول غير المراقب"));
                        ui.add_space(4.0);
                        ui.checkbox(
                            &mut sv.storage.unattended_enabled,
                            ar("تفعيل الوصول غير المراقب"),
                        );
                        ui.horizontal(|ui| {
                            ui.label(ar("كلمة مرور الوصول غير المراقب:"));
                            ui.add_enabled(
                                sv.storage.unattended_enabled,
                                egui::TextEdit::singleline(sv.new_unattended_pw)
                                    .password(true)
                                    .hint_text(ar("أدخل كلمة مرور جديدة")),
                            );
                            if ui.button(ar("تعطيل")).clicked() {
                                sv.storage.unattended_password_hash = None;
                                let _ = sv.cmd_tx.send(UiCommand::SetUnattendedPassword(None));
                                *sv.status_banner =
                                    Some("تم تعطيل كلمة مرور الوصول غير المراقب".into());
                            }
                        });
                        ui.checkbox(
                            &mut sv.storage.allow_save_login_tokens,
                            ar("السماح للأجهزة الأخرى بحفظ بيانات الدخول لهذا الجهاز"),
                        );
                        if ui.button(ar("مسح كافة الرموز المحفوظة")).clicked() {
                            sv.storage.sessions.clear();
                            sv.storage.save();
                            *sv.status_banner = Some("تم مسح كافة الجلسات والرموز المحفوظة".into());
                        }
                    });

                    ui.add_space(8.0);
                    egui::Frame::group(ui.style()).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.checkbox(
                            &mut sv.storage.override_standard_permissions,
                            ar("تجاوز الصلاحيات القياسية — يُسمح للمستخدمين الآخرين بـ:"),
                        );
                        ui.horizontal(|ui| {
                            for (prof, lbl) in [
                                (PermissionProfile::Default, "افتراضي"),
                                (PermissionProfile::ScreenSharing, "مشاهدة فقط"),
                                (PermissionProfile::FullAccess, "وصول كامل"),
                            ] {
                                if ui
                                    .selectable_label(sv.storage.default_profile == prof, ar(lbl))
                                    .clicked()
                                {
                                    sv.storage.default_profile = prof;
                                    sv.storage.default_permissions =
                                        SessionPermissions::from_profile(prof);
                                }
                            }
                        });
                        ui.checkbox(
                            &mut sv.storage.default_permissions.allow_audio,
                            ar("سماع مخرجات الصوت من جهازي"),
                        );
                        ui.checkbox(
                            &mut sv.storage.default_permissions.allow_input,
                            ar("التحكم بالماوس والكيبورد"),
                        );
                        ui.checkbox(
                            &mut sv.storage.default_permissions.allow_clipboard,
                            ar("مزامنة الحافظة"),
                        );
                        ui.checkbox(
                            &mut sv.storage.default_permissions.allow_file_transfer,
                            ar("نقل الملفات"),
                        );
                        ui.checkbox(
                            &mut sv.storage.default_permissions.allow_system_control,
                            ar("أوامر النظام وقفل الشاشة"),
                        );
                    });

                    ui.add_space(8.0);
                    egui::Frame::group(ui.style()).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.strong(ar("قائمة التحكم بالوصول"));
                        ui.checkbox(
                            &mut sv.storage.whitelist_enabled,
                            t(
                                &sv.storage.language,
                                "السماح فقط للأجهزة المدرجة في قائمة السماح",
                                "Allow only devices in the Allowlist",
                            ),
                        );
                        if sv.storage.whitelist_enabled {
                            ui.label(t(
                                &sv.storage.language,
                                "المعرفات المسموح لها (مفصولة بفاصلة):",
                                "Allowed IDs (comma-separated):",
                            ));
                            ui.text_edit_singleline(sv.acl_input);
                        }
                        ui.add_space(4.0);
                        ui.checkbox(
                            &mut sv.storage.auto_lock_on_disconnect,
                            l(&sv.storage.language, "auto_lock_disconnect"),
                        );
                    });
                }

                SettingsSection::Privacy => {
                    ui.horizontal(|ui| {
                        ui.label(ar("اسم العرض:"));
                        ui.text_edit_singleline(sv.device_alias_input);
                    });
                    ui.add_space(6.0);
                    ui.checkbox(
                        &mut sv.storage.hide_wallpaper,
                        ar("إخفاء خلفية سطح المكتب أثناء الجلسة"),
                    );
                    ui.checkbox(
                        &mut sv.storage.default_privacy_mode,
                        ar("تفعيل وضع الخصوصية وحجب الشاشة افتراضياً"),
                    );
                    ui.add_space(10.0);
                    if ui.button(ar("مسح سجل الجلسات الأخيرة")).clicked() {
                        sv.storage.sessions.clear();
                        sv.storage.save();
                        *sv.status_banner = Some("تم مسح سجل الجلسات الأخيرة".into());
                    }
                }

                SettingsSection::Display => {
                    ui.label(ar("جودة البث الافتراضية:"));
                    ui.horizontal(|ui| {
                        for (q, lbl) in [
                            (StreamQuality::Fast, "سريع"),
                            (StreamQuality::Balanced, "متوازن"),
                            (StreamQuality::HighQuality, "دقة عالية"),
                        ] {
                            if ui
                                .selectable_label(sv.storage.default_quality == q, ar(lbl))
                                .clicked()
                            {
                                sv.storage.default_quality = q;
                            }
                        }
                    });
                    ui.add_space(6.0);
                    ui.label(ar("وضع العرض الافتراضي:"));
                    ui.horizontal(|ui| {
                        if ui
                            .selectable_label(sv.storage.default_fit_mode, ar("ملاءمة الشاشة"))
                            .clicked()
                        {
                            sv.storage.default_fit_mode = true;
                        }
                        if ui
                            .selectable_label(!sv.storage.default_fit_mode, ar("الحجم الأصلي"))
                            .clicked()
                        {
                            sv.storage.default_fit_mode = false;
                        }
                    });
                    ui.add_space(6.0);
                    ui.checkbox(
                        &mut sv.storage.show_remote_cursor,
                        ar("إظهار مؤشر الماوس البعيد"),
                    );
                }

                SettingsSection::Audio => {
                    ui.checkbox(
                        &mut sv.storage.audio_muted_by_default,
                        ar("كتم صوت الجهاز البعيد افتراضياً عند بدء الجلسة"),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(ar("جهاز الإخراج الصوتي:"));
                        egui::ComboBox::from_id_salt("audio_out_combo")
                            .selected_text(&sv.storage.audio_output_device)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut sv.storage.audio_output_device,
                                    "الافتراضي للنظام".to_string(),
                                    ar("الافتراضي للنظام"),
                                );
                                for dev in sv.cached_audio_devices.iter() {
                                    ui.selectable_value(
                                        &mut sv.storage.audio_output_device,
                                        dev.clone(),
                                        dev,
                                    );
                                }
                            });
                        if ui.button(ar("تحديث")).clicked() {
                            let _ = sv.cmd_tx.send(UiCommand::RefreshAudioDevices);
                        }
                    });
                }

                SettingsSection::Connection => {
                    settings_card(ui).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.strong(ar("خادم الإشارة و STUN / TURN"));
                        ui.add_space(6.0);
                        egui::Grid::new("conn_settings_grid")
                            .num_columns(2)
                            .spacing([12.0, 8.0])
                            .show(ui, |ui| {
                                ui.label(ar("خادم الإشارة:"));
                                ui.add(
                                    egui::TextEdit::singleline(&mut sv.storage.server_url)
                                        .desired_width(320.0),
                                );
                                ui.end_row();

                                ui.label("STUN:");
                                ui.add(
                                    egui::TextEdit::singleline(&mut sv.storage.stun_server)
                                        .desired_width(320.0),
                                );
                                ui.end_row();

                                ui.label("TURN:");
                                ui.add(
                                    egui::TextEdit::singleline(&mut sv.storage.turn_server)
                                        .desired_width(320.0),
                                );
                                ui.end_row();

                                ui.label(ar("مستخدم TURN:"));
                                ui.add(
                                    egui::TextEdit::singleline(&mut sv.storage.turn_username)
                                        .desired_width(320.0),
                                );
                                ui.end_row();

                                ui.label(ar("كلمة مرور TURN:"));
                                ui.add(
                                    egui::TextEdit::singleline(&mut sv.storage.turn_password)
                                        .password(true)
                                        .desired_width(320.0),
                                );
                                ui.end_row();
                            });
                        ui.add_space(8.0);
                        ui.checkbox(
                            &mut sv.storage.direct_p2p_enabled,
                            ar("تفعيل الاتصال المباشر عبر الشبكة"),
                        );
                        ui.checkbox(
                            &mut sv.storage.lan_discovery_enabled,
                            ar("تفعيل اكتشاف الأجهزة في الشبكة المحلية"),
                        );
                        ui.checkbox(
                            &mut sv.storage.prefer_tailscale,
                            ar("تفضيل Tailscale تلقائياً عند توفره"),
                        );
                        ui.checkbox(
                            &mut sv.storage.auto_refresh_endpoints,
                            ar("تحديث العنوان تلقائياً في الخلفية"),
                        );
                    });
                    ui.add_space(12.0);
                    settings_card(ui).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.strong(ar("حالة السيرفر المدمج والمنافذ (الاتصال من أي مكان)"));
                        ui.add_space(6.0);
                        let ns = sv.network_status;
                        ui.colored_label(
                            if ns.server_listening { STATUS_GREEN } else { ANYDESK_RED },
                            if ns.server_listening {
                                ar("● الخادم المدمج يعمل تلقائياً على المنفذ 9000")
                            } else {
                                ar("● الخادم المدمج لم يبدأ أو المنفذ 9000 مستخدم")
                            },
                        );
                        ui.colored_label(
                            if ns.firewall_ok { STATUS_GREEN } else { ANYDESK_RED },
                            if ns.firewall_ok {
                                ar("● جدار حماية Windows: المنافذ مفتوحة")
                            } else {
                                ar("● جدار حماية Windows: شغّل البرنامج كمسؤول لفتح المنافذ")
                            },
                        );
                        ui.colored_label(
                            if ns.upnp_mapped { STATUS_GREEN } else { egui::Color32::GRAY },
                            if ns.upnp_mapped {
                                ar("● راوتر الشبكة (UPnP): المنفذ 9000 مفتوح تلقائياً")
                            } else {
                                ar("● راوتر الشبكة (UPnP): غير متاح (افتح المنفذ 9000 أو استخدم VPS)")
                            },
                        );
                        if let Some(ref lip) = ns.local_ip {
                            let lan_url = format!("ws://{lip}:9000");
                            ui.horizontal(|ui| {
                                ui.label(ar("رابط الشبكة المحلية:"));
                                ui.monospace(&lan_url);
                                if ui.small_button(ar("نسخ")).clicked() {
                                    ui.ctx().copy_text(lan_url);
                                }
                            });
                        }
                        if let Some(ref pip) = ns.public_ip {
                            let pub_url = format!("ws://{pip}:9000");
                            ui.horizontal(|ui| {
                                ui.label(ar("رابط الإنترنت المباشر:"));
                                ui.monospace(&pub_url);
                                if ui.small_button(ar("نسخ")).clicked() {
                                    ui.ctx().copy_text(pub_url);
                                }
                            });
                        }
                        ui.add_space(6.0);
                        if ui.button(ar("إعادة فحص وفتح المنافذ الآن")).clicked() {
                            let _ = sv.cmd_tx.send(UiCommand::RefreshPortForwarding);
                        }
                    });
                    ui.add_space(12.0);
                    settings_card(ui).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.strong(ar("واجهة الأتمتة المحلية (n8n / Webhook API)"));
                        ui.add_space(6.0);
                        ui.checkbox(
                            &mut sv.storage.local_api_enabled,
                            ar("تفعيل خادم API المحلي (GET /api/status · POST /api/wake)"),
                        );
                        ui.horizontal(|ui| {
                            ui.label(ar("المنفذ:"));
                            let mut port_str = sv.storage.local_api_port.to_string();
                            if ui.add(egui::TextEdit::singleline(&mut port_str).desired_width(80.0)).changed() {
                                if let Ok(p) = port_str.parse::<u16>() {
                                    sv.storage.local_api_port = p;
                                }
                            }
                            ui.label(ar("رمز Bearer Token:"));
                            ui.add(
                                egui::TextEdit::singleline(&mut sv.storage.local_api_token)
                                    .password(true)
                                    .desired_width(180.0),
                            );
                            if ui.button(ar("توليد رمز")).clicked() {
                                let ts = std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .map(|d| d.as_nanos())
                                    .unwrap_or(12345);
                                sv.storage.local_api_token = format!("dlk_{ts:x}");
                            }
                        });
                    });
                }

                SettingsSection::FileTransfer => {
                    ui.horizontal(|ui| {
                        ui.label(ar("مجلد حفظ الملفات المستلمة:"));
                        ui.text_edit_singleline(&mut sv.storage.file_save_dir);
                    });
                    ui.add_space(6.0);
                    ui.checkbox(
                        &mut sv.storage.confirm_file_receive,
                        ar("طلب التأكيد قبل استلام الملفات"),
                    );
                }

                SettingsSection::Recording => {
                    ui.horizontal(|ui| {
                        ui.label(ar("مجلد حفظ تسجيلات الجلسة:"));
                        ui.text_edit_singleline(&mut sv.storage.recording_dir);
                    });
                    ui.add_space(6.0);
                    ui.checkbox(
                        &mut sv.storage.auto_record_sessions,
                        ar("التسجيل التلقائي للجلسات عند بدئها"),
                    );
                }

                SettingsSection::Printer => {
                    ui.checkbox(
                        &mut sv.storage.remote_printer_enabled,
                        ar("تفعيل الطباعة عن بُعد"),
                    );
                    ui.add_space(8.0);
                    let current_printer = if sv.storage.selected_printer.is_empty() {
                        ar("الطابعة الافتراضية للنظام")
                    } else {
                        sv.storage.selected_printer.clone()
                    };
                    ui.horizontal(|ui| {
                        ui.label(ar("الطابعة المحلية المستخدمة:"));
                        egui::ComboBox::from_id_salt("windows_printers_combo")
                            .selected_text(current_printer)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut sv.storage.selected_printer,
                                    String::new(),
                                    ar("الطابعة الافتراضية للنظام"),
                                );
                                for p in sv.cached_printers.iter() {
                                    ui.selectable_value(
                                        &mut sv.storage.selected_printer,
                                        p.clone(),
                                        p,
                                    );
                                }
                            });
                        if ui.button(ar("تحديث الطابعات")).clicked() {
                            let _ = sv.cmd_tx.send(UiCommand::RefreshPrinters);
                        }
                    });
                }

                SettingsSection::WakeOnLan => {
                    ui.checkbox(
                        &mut sv.storage.wol_enabled,
                        ar("تفعيل ميزة التشغيل عبر الشبكة"),
                    );
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(ar("اسم الجهاز:"));
                        ui.add(
                            egui::TextEdit::singleline(sv.wol_name_input)
                                .desired_width(110.0)
                                .hint_text("Office-PC"),
                        );
                        ui.label("MAC:");
                        ui.add(
                            egui::TextEdit::singleline(&mut sv.storage.wol_mac)
                                .desired_width(150.0)
                                .hint_text("AA:BB:CC:DD:EE:FF"),
                        );
                        if ui.button(ar("إضافة")).clicked() {
                            match build_wol_magic_packet(&sv.storage.wol_mac) {
                                Ok(_) => {
                                    let name = if sv.wol_name_input.trim().is_empty() {
                                        "جهاز شبكة".to_string()
                                    } else {
                                        sv.wol_name_input.trim().to_string()
                                    };
                                    sv.storage.wol_devices.push(WolDevice {
                                        name,
                                        mac: sv.storage.wol_mac.trim().to_uppercase(),
                                    });
                                    sv.storage.save();
                                    sv.wol_name_input.clear();
                                    *sv.wol_feedback =
                                        Some((true, "تمت إضافة الجهاز إلى قائمة التشغيل".into()));
                                }
                                Err(err) => *sv.wol_feedback = Some((false, err)),
                            }
                        }
                        if ui.button(ar("⚡ إرسال فوري")).clicked() {
                            match send_wol_magic_packet(&sv.storage.wol_mac) {
                                Ok(()) => {
                                    *sv.wol_feedback =
                                        Some((true, "تم إرسال حزمة Wake-On-LAN بنجاح".into()));
                                }
                                Err(err) => *sv.wol_feedback = Some((false, err)),
                            }
                        }
                    });

                    if let Some((ok, msg)) = sv.wol_feedback.as_ref() {
                        let col = if *ok { STATUS_GREEN } else { ANYDESK_RED };
                        ui.colored_label(col, ar(msg));
                    }

                    ui.add_space(8.0);
                    let mut remove_idx: Option<usize> = None;
                    for (idx, dev) in sv.storage.wol_devices.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.strong(&dev.name);
                            ui.label(&dev.mac);
                            if ui.small_button(ar("⚡ تشغيل")).clicked() {
                                match send_wol_magic_packet(&dev.mac) {
                                    Ok(()) => {
                                        *sv.wol_feedback = Some((
                                            true,
                                            format!("تم إرسال حزمة التشغيل إلى {}", dev.name),
                                        ));
                                    }
                                    Err(err) => *sv.wol_feedback = Some((false, err)),
                                }
                            }
                            if ui.small_button("🗑").clicked() {
                                remove_idx = Some(idx);
                            }
                        });
                    }
                    if let Some(i) = remove_idx {
                        sv.storage.wol_devices.remove(i);
                        sv.storage.save();
                    }
                }

                SettingsSection::LicenseKey => {
                    let today = current_yyyymmdd();
                    let hw = hardware_fingerprint();
                    let active_info = verify_license_key(&sv.storage.license_key, today).ok();
                    let active_tier = active_info
                        .as_ref()
                        .map(|i| i.tier)
                        .unwrap_or(LicenseTier::Free);
                    let ent = active_tier.entitlements();

                    // Card 1: Current License Details
                    settings_card(ui).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.strong(ar("الترخيص الحالي"));
                        ui.add_space(6.0);
                        if let Some(ref info) = active_info {
                            let days_txt = match info.days_remaining(today) {
                                Some(d) => format!(
                                    "{} ({} {} يوم)",
                                    info.formatted_expiry(),
                                    ar("متبقي"),
                                    d.max(0)
                                ),
                                None => ar("مدى الحياة"),
                            };
                            ui.colored_label(
                                STATUS_GREEN,
                                format!("● {} — {}", info.tier.display_name(), ar("نشط")),
                            );
                            ui.add_space(4.0);
                            egui::Grid::new("license_details_grid")
                                .num_columns(2)
                                .spacing([16.0, 4.0])
                                .show(ui, |ui| {
                                    ui.label(ar("المرخّص له:"));
                                    ui.strong(&info.holder);
                                    ui.end_row();

                                    ui.label(ar("رقم الترخيص:"));
                                    ui.monospace(&info.id);
                                    ui.end_row();

                                    ui.label(ar("الصلاحية:"));
                                    ui.label(days_txt);
                                    ui.end_row();

                                    ui.label(ar("الأجهزة المسموحة:"));
                                    ui.label(info.max_devices.to_string());
                                    ui.end_row();

                                    ui.label(ar("الجلسات المتزامنة:"));
                                    ui.label(if info.max_sessions >= 99 {
                                        ar("غير محدود")
                                    } else {
                                        info.max_sessions.to_string()
                                    });
                                    ui.end_row();

                                    ui.label(ar("قفل الجهاز:"));
                                    ui.label(match &info.hardware_id {
                                        Some(bound) => ar(&format!("مرتبط بهذا الجهاز ({bound})")),
                                        None => ar("مفتاح مرن (غير مقيد بجهاز)"),
                                    });
                                    ui.end_row();
                                });
                        } else {
                            ui.label(format!("● {}", LicenseTier::Free.display_name()));
                        }

                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label(ar("بصمة هذا الجهاز:"));
                            ui.monospace(hw);
                            if ui.small_button(ar("نسخ")).clicked() {
                                ui.ctx().copy_text(hw.to_string());
                                *sv.license_feedback =
                                    Some((true, format!("تم نسخ بصمة الجهاز: {hw}")));
                            }
                        });

                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            let rm_btn = egui::Button::new(
                                egui::RichText::new(ar("إلغاء التفعيل"))
                                    .color(egui::Color32::WHITE),
                            )
                            .fill(egui::Color32::from_rgb(235, 110, 105));
                            if ui.add_enabled(active_info.is_some(), rm_btn).clicked() {
                                sv.storage.license_key.clear();
                                sv.storage.save();
                                *sv.license_feedback =
                                    Some((true, "تم مسح المفتاح والعودة للنسخة المجانية".into()));
                            }
                            if active_info.is_some() && ui.button(ar("نسخ المفتاح")).clicked() {
                                ui.ctx().copy_text(sv.storage.license_key.clone());
                                *sv.license_feedback =
                                    Some((true, "تم نسخ مفتاح الترخيص إلى الحافظة".into()));
                            }
                        });
                    });

                    ui.add_space(10.0);

                    // Card 2: Tier Entitlements Matrix
                    settings_card(ui).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.strong(ar("الميزات المتاحة في خطتك الحالية"));
                        ui.add_space(6.0);
                        let effective_sessions = active_info
                            .as_ref()
                            .map(|i| i.max_sessions as usize)
                            .unwrap_or(ent.max_concurrent_sessions);
                        let sess_str = if effective_sessions >= 99 {
                            ar("غير محدود")
                        } else {
                            effective_sessions.to_string()
                        };
                        let rows: [(&str, bool, Option<String>); 8] = [
                            ("الجلسات المتزامنة", true, Some(sess_str)),
                            ("البث عالي الدقة (High Quality)", ent.high_quality_video, None),
                            ("تسجيل الجلسات", ent.session_recording, None),
                            ("اللوح الأبيض التفاعلي", ent.whiteboard, None),
                            ("التشغيل عبر الشبكة (WOL)", ent.wake_on_lan, None),
                            ("قائمة التحكم بالوصول (ACL)", ent.access_control_list, None),
                            ("وضع الخصوصية (حجب الشاشة)", ent.privacy_mode, None),
                            ("الطباعة عن بُعد", ent.remote_printing, None),
                        ];
                        egui::Grid::new("license_entitlements_grid")
                            .num_columns(2)
                            .spacing([20.0, 4.0])
                            .show(ui, |ui| {
                                for (idx, (label, enabled, custom)) in rows.iter().enumerate() {
                                    let mark = if *enabled { "✓" } else { "✗" };
                                    let col = if *enabled {
                                        STATUS_GREEN
                                    } else {
                                        egui::Color32::GRAY
                                    };
                                    let txt = match custom {
                                        Some(val) => ar(&format!("{mark} {label}: {val}")),
                                        None => ar(&format!("{mark} {label}")),
                                    };
                                    ui.colored_label(col, txt);
                                    if idx % 2 == 1 {
                                        ui.end_row();
                                    }
                                }
                            });
                    });

                    ui.add_space(10.0);

                    // Card 3: Activate / Change License Key
                    settings_card(ui).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.strong(ar("تفعيل أو تغيير مفتاح الترخيص"));
                        ui.add_space(6.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut sv.storage.license_key)
                                .desired_width(ui.available_width())
                                .hint_text("DSK2.<PAYLOAD>.<SIGNATURE>"),
                        );
                        ui.add_space(8.0);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let reg_btn = egui::Button::new(
                                egui::RichText::new(ar("تفعيل المفتاح"))
                                    .color(egui::Color32::WHITE),
                            )
                            .fill(STATUS_GREEN);
                            if ui.add(reg_btn).clicked() {
                                match verify_license_key(&sv.storage.license_key, today) {
                                    Ok(info) => {
                                        sv.storage.license_key =
                                            sv.storage.license_key.trim().to_string();
                                        sv.storage.save();
                                        *sv.license_feedback = Some((
                                            true,
                                            format!(
                                                "تم تفعيل {} بنجاح لـ {} ({})",
                                                info.tier.display_name(),
                                                info.holder,
                                                info.formatted_expiry()
                                            ),
                                        ));
                                    }
                                    Err(err) => {
                                        *sv.license_feedback = Some((false, err));
                                    }
                                }
                            }
                            if ui.button(ar("لصق من الحافظة")).clicked() {
                                if let Ok(mut cb) = arboard::Clipboard::new() {
                                    if let Ok(text) = cb.get_text() {
                                        sv.storage.license_key = text.trim().to_string();
                                    }
                                }
                            }
                            if ui.button(ar("📂 استيراد ملف أوفلاين")).clicked() {
                                let _ = sv.cmd_tx.send(UiCommand::ImportLicenseFile);
                            }
                        });
                    });

                    if let Some((ok, msg)) = sv.license_feedback.as_ref() {
                        ui.add_space(6.0);
                        let col = if *ok { STATUS_GREEN } else { ANYDESK_RED };
                        ui.colored_label(col, ar(msg));
                    }
                }

                SettingsSection::About => {
                    egui::Frame::none()
                        .fill(ANYDESK_RED)
                        .rounding(egui::Rounding::same(4.0))
                        .inner_margin(egui::Margin::symmetric(18.0, 16.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new("◆")
                                        .color(egui::Color32::WHITE)
                                        .size(28.0),
                                );
                                ui.strong(
                                    egui::RichText::new("DeskLink")
                                        .color(egui::Color32::WHITE)
                                        .size(24.0),
                                );
                            });
                        });

                    ui.add_space(10.0);
                    settings_card(ui).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.strong(ar("معلومات الإصدار"));
                        ui.add_space(6.0);
                        ui.label(ar(&format!("الإصدار: {}", env!("CARGO_PKG_VERSION"))));
                        match sv.server_status {
                            ServerStatus::Connected(id) => {
                                ui.label(ar(&format!("معرف الجهاز: {}", id.formatted())));
                                ui.label(ar("حالة الاتصال: متصل بالخادم"));
                            }
                            ServerStatus::Connecting => {
                                ui.label(ar("حالة الاتصال: جاري الاتصال..."));
                            }
                            ServerStatus::Disconnected => {
                                ui.label(ar("حالة الاتصال: منقطع"));
                            }
                        }
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui.button(ar("التحقق من التحديثات")).clicked() {
                                let _ = sv.cmd_tx.send(UiCommand::CheckForUpdates);
                            }
                            if ui.button(ar("اختبار التحكم محلياً (تحريك الماوس)")).clicked() {
                                match crate::input_inject::test_local_mouse_nudge() {
                                    Ok(sent) => {
                                        *sv.status_banner = Some(format!(
                                            "تم تحريك الماوس محلياً بنجاح (SendInput={sent})"
                                        ));
                                    }
                                    Err(err) => {
                                        *sv.status_banner = Some(format!("فشل تحريك الماوس: {err}"));
                                    }
                                }
                            }
                        });
                    });
                }
            });

        ui.separator();
        ui.horizontal(|ui| {
            let lang = sv.storage.language.as_str();
            if ui.button(l(lang, "enable_all")).clicked() {
                sv.storage.show_thumbnails = true;
                sv.storage.default_profile = PermissionProfile::FullAccess;
                sv.storage.default_permissions =
                    SessionPermissions::from_profile(PermissionProfile::FullAccess);
                sv.storage.show_remote_cursor = true;
                sv.storage.audio_muted_by_default = false;
                sv.storage.direct_p2p_enabled = true;
                sv.storage.lan_discovery_enabled = true;
                sv.storage.remote_printer_enabled = true;
                sv.storage.wol_enabled = true;
                sv.storage.auto_clipboard_sync = true;
                sv.storage.auto_record_sessions = true;
                sv.storage.hide_wallpaper = true;
                sv.storage.save();
                push_runtime_settings(sv.storage, sv.cmd_tx);
                *sv.status_banner = Some("تم تفعيل وحفظ جميع الخيارات بنجاح".into());
            }

            let save_btn = egui::Button::new(
                egui::RichText::new(l(&sv.storage.language, "save_settings"))
                    .color(egui::Color32::WHITE),
            )
            .fill(ANYDESK_RED);
            if ui.add(save_btn).clicked() {
                let trimmed_alias = sv.device_alias_input.trim().to_string();
                sv.storage.device_alias = if trimmed_alias.is_empty() {
                    None
                } else {
                    Some(trimmed_alias)
                };

                let new_pw = sv.new_unattended_pw.trim().to_string();
                if !new_pw.is_empty() {
                    let hash = ClientStorage::hash_password_salted(&new_pw);
                    sv.storage.unattended_password_hash = Some(hash.clone());
                    let _ = sv
                        .cmd_tx
                        .send(UiCommand::SetUnattendedPassword(Some(hash)));
                    sv.new_unattended_pw.clear();
                }

                sv.storage.server_url = sv.storage.server_url.trim().to_string();
                sv.storage.stun_server = sv.storage.stun_server.trim().to_string();
                sv.storage.turn_server = sv.storage.turn_server.trim().to_string();
                sv.storage.access_whitelist = sv
                    .acl_input
                    .split(',')
                    .filter_map(|s| s.trim().parse::<DeviceId>().ok())
                    .collect();
                sv.storage.save();

                let _ = sv.storage.apply_windows_autostart();
                let _ = sv
                    .cmd_tx
                    .send(UiCommand::SetDeviceName(sv.storage.effective_device_name()));
                push_runtime_settings(sv.storage, sv.cmd_tx);
                let _ = sv
                    .cmd_tx
                    .send(UiCommand::ConnectServer(sv.storage.server_url.clone()));
                *sv.status_banner = Some("تم حفظ جميع الإعدادات بنجاح".into());
            }
        });
    });
}

fn push_runtime_settings(storage: &ClientStorage, cmd_tx: &tokio_mpsc::UnboundedSender<UiCommand>) {
    let _ = cmd_tx.send(UiCommand::SetAccessControl {
        enabled: storage.whitelist_enabled,
        whitelist: storage.access_whitelist.clone(),
        default_permissions: storage.default_permissions.clone(),
    });
    let _ = cmd_tx.send(UiCommand::SetIceConfig(IceConfig {
        stun_server: storage.stun_server.clone(),
        turn_server: storage.turn_server.clone(),
        turn_username: storage.turn_username.clone(),
        turn_password: storage.turn_password.clone(),
        direct_p2p_enabled: storage.direct_p2p_enabled,
    }));
    let _ = cmd_tx.send(UiCommand::SetRuntimePrefs {
        file_save_dir: storage.file_save_dir.clone().into(),
        recording_dir: storage.recording_dir.clone().into(),
        hide_wallpaper: storage.hide_wallpaper,
        confirm_file_receive: storage.confirm_file_receive,
        lan_discovery: storage.lan_discovery_enabled,
        remote_printer_enabled: storage.remote_printer_enabled,
        selected_printer: storage.selected_printer.clone(),
        audio_output_device: storage.audio_output_device.clone(),
    });
    let _ = cmd_tx.send(UiCommand::SetNetworkPrefs {
        prefer_tailscale: storage.prefer_tailscale,
        auto_refresh_endpoints: storage.auto_refresh_endpoints,
        auto_lock_on_disconnect: storage.auto_lock_on_disconnect,
    });
}
