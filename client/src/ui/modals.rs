use crate::address_book::AddressBookEntry;
use crate::app::{
    install_with_options, is_installed_in_local_appdata, uninstall_from_local_appdata, ActiveTab,
    ChatEntry, DeskLinkApp,
};
use crate::arabic::ar;
use crate::bridge::UiCommand;
use crate::i18n::{l, t};
use crate::storage::ClientStorage;
use crate::ui::theme::{push_clipboard_history, ANYDESK_RED, STATUS_GREEN};
use common::{DeviceId, InputEvent, Modifiers, P2pControlMessage, PermissionProfile, SessionPermissions};
use eframe::egui;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

impl DeskLinkApp {
    pub(crate) fn render_modals(&mut self, ctx: &egui::Context) {
        // 1. Unattended password & Alias modal
        if self.show_password_modal {
            let mut open = true;
            egui::Window::new(ar("الأمان والاسم المستعار"))
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(ar("الاسم المستعار لهذا الجهاز:"));
                    ui.horizontal(|ui| {
                        ui.text_edit_singleline(&mut self.device_alias_input);
                        if ui.button(ar("حفظ الاسم")).clicked() {
                            let trimmed = self.device_alias_input.trim().to_string();
                            self.storage.device_alias = if trimmed.is_empty() {
                                None
                            } else {
                                Some(trimmed)
                            };
                            self.storage.save();
                            let _ = self.cmd_tx.send(UiCommand::SetDeviceName(
                                self.storage.effective_device_name(),
                            ));
                            let _ = self
                                .cmd_tx
                                .send(UiCommand::ConnectServer(self.storage.server_url.clone()));
                        }
                    });

                    ui.separator();
                    ui.label(ar("كلمة مرور الوصول غير المراقب:"));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_unattended_password)
                            .password(true)
                            .hint_text(ar("أدخل كلمة المرور الجديدة")),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button(ar("حفظ كلمة المرور")).clicked() {
                            let pw = self.new_unattended_password.trim();
                            if !pw.is_empty() {
                                let hash = ClientStorage::hash_password(pw);
                                self.storage.unattended_password_hash = Some(hash.clone());
                                self.storage.save();
                                let _ = self
                                    .cmd_tx
                                    .send(UiCommand::SetUnattendedPassword(Some(hash)));
                                self.status_banner =
                                    Some("تم حفظ كلمة مرور الوصول غير المراقب".into());
                                self.show_password_modal = false;
                            }
                        }
                        if ui.button(ar("تعطيل كلمة المرور")).clicked() {
                            self.storage.unattended_password_hash = None;
                            self.storage.save();
                            let _ = self.cmd_tx.send(UiCommand::SetUnattendedPassword(None));
                            self.status_banner = Some("تم تعطيل الوصول غير المراقب".into());
                            self.show_password_modal = false;
                        }
                    });
                });
            if !open {
                self.show_password_modal = false;
            }
        }

        // 1b. Installer Wizard Modal
        if self.show_install_modal {
            let mut open = true;
            let installed = is_installed_in_local_appdata();
            egui::Window::new(ar("معالج تثبيت البرنامج"))
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .default_width(400.0)
                .show(ctx, |ui| {
                    ui.label(ar("مسار التثبيت:"));
                    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
                        ui.monospace(
                            PathBuf::from(local)
                                .join("DeskLink")
                                .join("DeskLink.exe")
                                .to_string_lossy()
                                .to_string(),
                        );
                    }
                    ui.add_space(6.0);
                    ui.checkbox(
                        &mut self.install_desktop_shortcut,
                        ar("إنشاء اختصار على سطح المكتب"),
                    );
                    ui.checkbox(
                        &mut self.install_start_menu_shortcut,
                        ar("إنشاء اختصار في قائمة ابدأ"),
                    );
                    ui.checkbox(
                        &mut self.install_autostart,
                        ar("تشغيل تلقائي مع بدء تشغيل النظام"),
                    );
                    ui.checkbox(
                        &mut self.install_firewall,
                        ar("فتح منافذ جدار الحماية تلقائياً"),
                    );
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        let btn_text = if installed {
                            "تحديث التثبيت"
                        } else {
                            "تثبيت الآن"
                        };
                        let install_btn = egui::Button::new(
                            egui::RichText::new(ar(btn_text)).color(egui::Color32::WHITE),
                        )
                        .fill(STATUS_GREEN);
                        if ui.add_enabled(self.install_rx.is_none(), install_btn).clicked() {
                            self.storage.auto_start = self.install_autostart;
                            let _ = self.storage.apply_windows_autostart();
                            self.storage.save();
                            let d_sc = self.install_desktop_shortcut;
                            let s_sc = self.install_start_menu_shortcut;
                            let auto_s = self.install_autostart;
                            let fw = self.install_firewall;
                            let (tx, rx) = mpsc::channel();
                            self.install_rx = Some(rx);
                            let ctx_inst = ctx.clone();
                            std::thread::spawn(move || {
                                let res = install_with_options(d_sc, s_sc, auto_s, fw)
                                    .map(|dest| format!("تم التثبيت بنجاح في: {}", dest.display()));
                                let _ = tx.send(res);
                                ctx_inst.request_repaint();
                            });
                            self.status_banner = Some("جاري التثبيت...".into());
                        }

                        if installed {
                            let rm_btn = egui::Button::new(
                                egui::RichText::new(ar("إلغاء التثبيت"))
                                    .color(egui::Color32::WHITE),
                            )
                            .fill(ANYDESK_RED);
                            if ui.add_enabled(self.install_rx.is_none(), rm_btn).clicked() {
                                self.storage.auto_start = false;
                                let _ = self.storage.apply_windows_autostart();
                                self.storage.save();
                                let (tx, rx) = mpsc::channel();
                                self.install_rx = Some(rx);
                                let ctx_uninst = ctx.clone();
                                std::thread::spawn(move || {
                                    let res = uninstall_from_local_appdata()
                                        .map(|()| "تمت إزالة التثبيت والاختصارات بنجاح".to_string());
                                    let _ = tx.send(res);
                                    ctx_uninst.request_repaint();
                                });
                                self.status_banner = Some("جاري إزالة التثبيت...".into());
                            }
                        }
                    });
                });
            if !open {
                self.show_install_modal = false;
            }
        }

        if self.show_ab_modal {
            let mut open = true;
            egui::Window::new(ar("إضافة / تعديل جهاز في دفتر العناوين"))
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .default_width(360.0)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    egui::Grid::new("ab_edit_grid")
                        .num_columns(2)
                        .spacing([10.0, 8.0])
                        .show(ui, |ui| {
                            ui.label(ar("المعرّف (9 أرقام):"));
                            ui.text_edit_singleline(&mut self.ab_edit_id);
                            ui.end_row();

                            ui.label(ar("الاسم المستعار:"));
                            ui.text_edit_singleline(&mut self.ab_edit_alias);
                            ui.end_row();

                            ui.label(ar("المجموعة:"));
                            ui.text_edit_singleline(&mut self.ab_edit_group);
                            ui.end_row();

                            ui.label(ar("ملاحظات:"));
                            ui.text_edit_singleline(&mut self.ab_edit_notes);
                            ui.end_row();
                        });
                    ui.add_space(6.0);
                    ui.checkbox(&mut self.ab_edit_fav, ar("إضافة للمفضلة ★"));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        let save_btn = egui::Button::new(
                            egui::RichText::new(ar("حفظ")).color(egui::Color32::WHITE),
                        )
                        .fill(ANYDESK_RED);
                        if ui.add(save_btn).clicked() {
                            match self.ab_edit_id.trim().parse::<DeviceId>() {
                                Ok(pid) => {
                                    let alias = if self.ab_edit_alias.trim().is_empty() {
                                        pid.formatted()
                                    } else {
                                        self.ab_edit_alias.trim().to_string()
                                    };
                                    let group = if self.ab_edit_group.trim().is_empty() {
                                        "عام".to_string()
                                    } else {
                                        self.ab_edit_group.trim().to_string()
                                    };
                                    let now = std::time::SystemTime::now()
                                        .duration_since(std::time::UNIX_EPOCH)
                                        .map(|d| d.as_secs())
                                        .unwrap_or(0);
                                    self.address_book.upsert(AddressBookEntry {
                                        peer_id: pid,
                                        alias,
                                        group,
                                        notes: self.ab_edit_notes.trim().to_string(),
                                        last_connected_at: now,
                                        is_favorite: self.ab_edit_fav,
                                    });
                                    self.address_book.save();
                                    self.show_ab_modal = false;
                                }
                                Err(_) => {
                                    self.status_banner =
                                        Some("يرجى إدخال معرّف صحيح من 9 أرقام".into());
                                }
                            }
                        }
                        if ui.button(ar("إلغاء")).clicked() {
                            self.show_ab_modal = false;
                        }
                    });
                });
            if !open {
                self.show_ab_modal = false;
            }
        }

        // 1c. Permissions Quick Editor Modal
        if self.show_permissions_modal {
            let mut open = true;
            egui::Window::new(ar("صلاحيات الجلسات الواردة"))
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .default_width(380.0)
                .show(ctx, |ui| {
                    ui.label(ar("ملف الصلاحيات السريع:"));
                    ui.horizontal(|ui| {
                        for (prof, lbl) in [
                            (PermissionProfile::FullAccess, "وصول كامل"),
                            (PermissionProfile::Default, "الافتراضي"),
                            (PermissionProfile::ScreenSharing, "مشاهدة فقط"),
                        ] {
                            let sel = self.storage.default_profile == prof;
                            if ui.selectable_label(sel, ar(lbl)).clicked() {
                                self.storage.default_profile = prof;
                                self.storage.default_permissions =
                                    SessionPermissions::from_profile(prof);
                                self.storage.save();
                            }
                        }
                    });
                    ui.separator();
                    let p = &mut self.storage.default_permissions;
                    let mut changed = false;
                    changed |= ui
                        .checkbox(&mut p.allow_input, ar("التحكم بالماوس ولوحة المفاتيح"))
                        .changed();
                    changed |= ui
                        .checkbox(&mut p.allow_clipboard, ar("الوصول إلى الحافظة"))
                        .changed();
                    changed |= ui
                        .checkbox(&mut p.allow_file_transfer, ar("استخدام مدير الملفات ونقلها"))
                        .changed();
                    changed |= ui
                        .checkbox(&mut p.allow_audio, ar("سماع صوت هذا الجهاز"))
                        .changed();
                    changed |= ui
                        .checkbox(&mut p.allow_system_control, ar("قفل الشاشة وأوامر النظام"))
                        .changed();
                    if changed {
                        self.storage.save();
                    }
                    ui.add_space(8.0);
                    if ui.button(ar("حفظ وإغلاق")).clicked() {
                        self.storage.save();
                        self.status_banner = Some("تم حفظ الصلاحيات القياسية بنجاح".into());
                        self.show_permissions_modal = false;
                    }
                });
            if !open {
                self.show_permissions_modal = false;
            }
        }

        // 3. On-demand remote password prompt
        if let Some(target) = self.connect_pw_target.clone() {
            let mut open = true;
            egui::Window::new(ar("إدخال كلمة مرور الجهاز البعيد"))
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(format!("{} {}", ar("الجهاز:"), target.formatted()));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.connect_pw_input)
                            .password(true)
                            .hint_text(ar("كلمة مرور الوصول غير المراقب")),
                    );
                    ui.add_space(8.0);
                    if ui.button(ar("اتصال الآن")).clicked() {
                        let pw = self.connect_pw_input.clone();
                        self.connect_pw_target = None;
                        self.connect_to_id(target, Some(&pw));
                    }
                });
            if !open {
                self.connect_pw_target = None;
            }
        }

        // 4. Rename & Notes saved session modal
        if let Some(target) = self.rename_target.clone() {
            let mut open = true;
            egui::Window::new(ar("تعديل اسم الجهاز والملاحظات"))
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(ar("الاسم:"));
                    ui.text_edit_singleline(&mut self.rename_input);
                    ui.add_space(4.0);
                    ui.label(ar("ملاحظات:"));
                    ui.text_edit_multiline(&mut self.rename_notes_input);
                    ui.add_space(6.0);
                    if ui.button(ar("حفظ")).clicked() {
                        let new_name = self.rename_input.clone();
                        let new_notes = self.rename_notes_input.clone();
                        self.storage
                            .update_session_details(&target, new_name, new_notes);
                        self.rename_target = None;
                    }
                });
            if !open {
                self.rename_target = None;
            }
        }

        // 4b. Professional Waiting / Connecting Dialog
        if let Some(target) = self.connecting_target.clone() {
            let mut cancel = false;
            egui::Window::new(ar("جاري الاتصال"))
                .title_bar(false)
                .collapsible(false)
                .resizable(false)
                .default_width(360.0)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    egui::Frame::none()
                        .fill(ANYDESK_RED)
                        .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.strong(
                                egui::RichText::new(ar("جاري تأسيس الاتصال"))
                                    .color(egui::Color32::WHITE)
                                    .size(15.0),
                            );
                        });
                    ui.add_space(14.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            egui::RichText::new(target.formatted())
                                .size(26.0)
                                .strong()
                                .color(ANYDESK_RED),
                        );
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            ui.add_space(40.0);
                            ui.spinner();
                            ui.add_space(8.0);
                            ui.label(ar("بانتظار موافقة الجهاز البعيد..."));
                        });
                        ui.add_space(16.0);
                        let cancel_btn = egui::Button::new(
                            egui::RichText::new(ar("إلغاء الاتصال"))
                                .color(egui::Color32::WHITE),
                        )
                        .fill(ANYDESK_RED)
                        .min_size(egui::vec2(130.0, 30.0));
                        if ui.add(cancel_btn).clicked() {
                            cancel = true;
                        }
                    });
                    ui.add_space(6.0);
                });
            if cancel {
                self.connecting_target = None;
                self.status_banner = Some("تم إلغاء طلب الاتصال".into());
            }
        }

        // 5. Incoming ConnectRequest dialog with Permission Profiles
        if let Some(mut req) = self.pending_request.take() {
            let mut keep_open = true;
            let mut decision: Option<bool> = None;

            egui::Window::new(ar("طلب اتصال وارد"))
                .title_bar(false)
                .collapsible(false)
                .resizable(false)
                .default_width(410.0)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    egui::Frame::none()
                        .fill(ANYDESK_RED)
                        .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.strong(
                                    egui::RichText::new(ar("طلب اتصال وارد"))
                                        .color(egui::Color32::WHITE)
                                        .size(15.0),
                                );
                            });
                        });

                    ui.add_space(10.0);
                    egui::Frame::none()
                        .fill(if self.storage.dark_mode {
                            egui::Color32::from_rgb(42, 44, 52)
                        } else {
                            egui::Color32::from_rgb(246, 247, 250)
                        })
                        .stroke(egui::Stroke::new(
                            1.0_f32,
                            egui::Color32::from_rgb(220, 222, 228),
                        ))
                        .rounding(egui::Rounding::same(4.0))
                        .inner_margin(egui::Margin::symmetric(12.0, 10.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.strong(&req.caller_name);
                                    ui.label(
                                        egui::RichText::new(req.from.formatted())
                                            .size(22.0)
                                            .color(ANYDESK_RED)
                                            .strong(),
                                    );
                                });
                            });
                        });

                    ui.add_space(10.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(ar("ملف الصلاحيات:"));
                        for (prof, lbl) in [
                            (PermissionProfile::FullAccess, "وصول كامل"),
                            (PermissionProfile::SupportNoFiles, "دعم فني بدون ملفات"),
                            (PermissionProfile::Default, "افتراضي"),
                            (PermissionProfile::ViewOnly, "مشاهدة فقط"),
                        ] {
                            if ui
                                .selectable_label(req.profile == prof, ar(lbl))
                                .clicked()
                            {
                                req.profile = prof;
                                req.permissions = SessionPermissions::from_profile(prof);
                            }
                        }
                    });
                    ui.separator();

                    ui.checkbox(
                        &mut req.permissions.allow_input,
                        ar("السماح بالتحكم بالماوس والكيبورد"),
                    );
                    ui.checkbox(
                        &mut req.permissions.allow_clipboard,
                        ar("السماح بمزامنة الحافظة"),
                    );
                    ui.checkbox(
                        &mut req.permissions.allow_file_transfer,
                        ar("السماح بنقل الملفات"),
                    );
                    ui.checkbox(&mut req.permissions.allow_audio, ar("السماح بنقل الصوت"));
                    ui.checkbox(
                        &mut req.permissions.allow_terminal,
                        ar("السماح بالطرفية الصامتة (Terminal)"),
                    );
                    ui.checkbox(
                        &mut req.permissions.allow_system_control,
                        ar("السماح بقفل الشاشة وإعادة التشغيل وحجبها (الخصوصية)"),
                    );
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        let accept_btn = egui::Button::new(
                            egui::RichText::new(ar("قبول"))
                                .color(egui::Color32::WHITE)
                                .strong(),
                        )
                        .fill(STATUS_GREEN)
                        .min_size(egui::vec2(120.0, 32.0));
                        if ui.add(accept_btn).clicked() {
                            decision = Some(true);
                            keep_open = false;
                        }
                        let reject_btn = egui::Button::new(
                            egui::RichText::new(ar("رفض"))
                                .color(egui::Color32::WHITE)
                                .strong(),
                        )
                        .fill(ANYDESK_RED)
                        .min_size(egui::vec2(100.0, 32.0));
                        if ui.add(reject_btn).clicked() {
                            decision = Some(false);
                            keep_open = false;
                        }
                    });
                });

            if let Some(accept) = decision {
                let _ = self.cmd_tx.send(UiCommand::RespondRequest {
                    caller: req.from,
                    accept,
                    permissions: req.permissions,
                });
            } else if keep_open {
                self.pending_request = Some(req);
            }
        }

        // 5b. Incoming File Transfer Confirmation dialog (when confirm_file_receive is enabled)
        if let Some(fc) = self.pending_file_confirm.take() {
            let mut keep_open = true;
            let mut decision: Option<bool> = None;
            egui::Window::new(ar("تأكيد استلام ملف"))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(format!(
                        "{} {} ({} B)",
                        ar("ملف وارد:"),
                        fc.file_name,
                        fc.total_size
                    ));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button(ar("قبول وحفظ")).clicked() {
                            decision = Some(true);
                            keep_open = false;
                        }
                        if ui.button(ar("رفض")).clicked() {
                            decision = Some(false);
                            keep_open = false;
                        }
                    });
                });
            if let Some(accept) = decision {
                let _ = self.cmd_tx.send(UiCommand::RespondFileConfirm {
                    peer_id: fc.peer_id,
                    transfer_id: fc.transfer_id,
                    accept,
                });
            } else if keep_open {
                self.pending_file_confirm = Some(fc);
            }
        }

        // 6. Session-specific modals (Clipboard & File Transfer)
        let ActiveTab::Session(active_peer) = self.active_tab.clone() else {
            return;
        };

        let mut refresh_local = false;
        if let Some(sess) = self.sessions.get_mut(&active_peer) {
            if sess.show_chat_panel {
                let mut open = true;
                egui::Window::new(ar("💬 الدردشة النصية"))
                    .open(&mut open)
                    .default_size([280.0, 360.0])
                    .resizable(true)
                    .show(ctx, |ui| {
                        egui::ScrollArea::vertical()
                            .stick_to_bottom(true)
                            .max_height(ui.available_height() - 48.0)
                            .show(ui, |ui| {
                                for entry in &sess.chat_history {
                                    if entry.is_self {
                                        ui.colored_label(
                                            ANYDESK_RED,
                                            ar(&format!("أنت: {}", entry.text)),
                                        );
                                    } else {
                                        ui.label(ar(&format!("{}: {}", entry.sender, entry.text)));
                                    }
                                }
                            });

                        ui.separator();
                        ui.horizontal(|ui| {
                            let resp = ui.text_edit_singleline(&mut sess.chat_input);
                            let enter_pressed =
                                resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            if (ui.button(ar("إرسال")).clicked() || enter_pressed)
                                && !sess.chat_input.trim().is_empty()
                            {
                                let text = sess.chat_input.trim().to_string();
                                sess.chat_input.clear();
                                sess.chat_history.push(ChatEntry {
                                    sender: "أنت".into(),
                                    text: text.clone(),
                                    is_self: true,
                                });
                                let _ = self.cmd_tx.send(UiCommand::SendChat {
                                    to: active_peer.clone(),
                                    text,
                                });
                            }
                        });
                    });
                if !open {
                    sess.show_chat_panel = false;
                }
            }

            if sess.show_clipboard_modal {
                let mut open = true;
                let lang = self.storage.language.clone();
                egui::Window::new(format!("📋 {}", l(&lang, "clipboard_history")))
                    .open(&mut open)
                    .default_size([440.0, 380.0])
                    .collapsible(false)
                    .show(ctx, |ui| {
                        ui.label(t(&lang, "أرسل نصاً إلى حافظة الجهاز الآخر:", "Send text to remote clipboard:"));
                        ui.text_edit_multiline(&mut sess.clipboard_draft);
                        ui.horizontal(|ui| {
                            if ui.button(t(&lang, "إرسال للحافظة البعيدة", "Send to Remote")).clicked() {
                                let txt = sess.clipboard_draft.clone();
                                push_clipboard_history(&mut sess.clipboard_history, txt.clone());
                                let _ = self.cmd_tx.send(UiCommand::SendClipboard {
                                    to: active_peer.clone(),
                                    text: txt,
                                });
                            }
                            if ui.button(t(&lang, "إرسال + لصق (Ctrl+V)", "Send + Paste")).clicked() {
                                let txt = sess.clipboard_draft.clone();
                                push_clipboard_history(&mut sess.clipboard_history, txt.clone());
                                let _ = self.cmd_tx.send(UiCommand::SendClipboard {
                                    to: active_peer.clone(),
                                    text: txt,
                                });
                                let ctrl = Modifiers { ctrl: true, ..Default::default() };
                                let _ = self.cmd_tx.send(UiCommand::SendControl {
                                    peer_id: active_peer.clone(),
                                    msg: P2pControlMessage::Input(InputEvent::KeyDown { key: "v".into(), modifiers: ctrl }),
                                });
                                let _ = self.cmd_tx.send(UiCommand::SendControl {
                                    peer_id: active_peer.clone(),
                                    msg: P2pControlMessage::Input(InputEvent::KeyUp { key: "v".into(), modifiers: ctrl }),
                                });
                            }
                            if ui.button(ar("🖼 إرسال صورة الحافظة")).clicked() {
                                if let Ok(mut cb) = arboard::Clipboard::new() {
                                    if let Ok(img) = cb.get_image() {
                                        if let Some(rgba) = image::RgbaImage::from_raw(
                                            img.width as u32,
                                            img.height as u32,
                                            img.bytes.into_owned(),
                                        ) {
                                            let mut png_bytes = Vec::new();
                                            let mut cursor = std::io::Cursor::new(&mut png_bytes);
                                            if image::DynamicImage::ImageRgba8(rgba)
                                                .write_to(&mut cursor, image::ImageFormat::Png)
                                                .is_ok()
                                                && png_bytes.len() <= 2 * 1024 * 1024
                                            {
                                                let _ = self.cmd_tx.send(UiCommand::SendControl {
                                                    peer_id: active_peer.clone(),
                                                    msg: P2pControlMessage::ClipboardImage {
                                                        width: img.width as u32,
                                                        height: img.height as u32,
                                                        png_bytes,
                                                    },
                                                });
                                                self.status_banner = Some("تم إرسال صورة الحافظة إلى الجهاز البعيد".into());
                                            } else {
                                                self.status_banner = Some("حجم صورة الحافظة يتجاوز الحد الأقصى (2 MB)".into());
                                            }
                                        }
                                    }
                                }
                            }
                        });
                        ui.separator();
                        ui.horizontal(|ui| {
                            ui.strong(t(&lang, "سجل الحافظة (آخر 20):", "Clipboard History (Last 20):"));
                            ui.add(
                                egui::TextEdit::singleline(&mut sess.clipboard_search)
                                    .desired_width(180.0)
                                    .hint_text(t(&lang, "🔍 بحث...", "🔍 Search...")),
                            );
                        });
                        let q = sess.clipboard_search.trim().to_lowercase();
                        egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                            let items: Vec<String> = sess
                                .clipboard_history
                                .iter()
                                .filter(|s| q.is_empty() || s.to_lowercase().contains(&q))
                                .cloned()
                                .collect();
                            if items.is_empty() {
                                ui.small(t(&lang, "لا توجد عناصر محفوظة بعد.", "No clipboard history yet."));
                            } else {
                                for item in items {
                                    let preview: String = item.chars().take(48).collect();
                                    ui.horizontal(|ui| {
                                        ui.label(preview);
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            if ui.small_button(t(&lang, "لصق على المضيف", "Paste")).clicked() {
                                                let _ = self.cmd_tx.send(UiCommand::SendClipboard {
                                                    to: active_peer.clone(),
                                                    text: item.clone(),
                                                });
                                                let ctrl = Modifiers { ctrl: true, ..Default::default() };
                                                let _ = self.cmd_tx.send(UiCommand::SendControl {
                                                    peer_id: active_peer.clone(),
                                                    msg: P2pControlMessage::Input(InputEvent::KeyDown { key: "v".into(), modifiers: ctrl }),
                                                });
                                                let _ = self.cmd_tx.send(UiCommand::SendControl {
                                                    peer_id: active_peer.clone(),
                                                    msg: P2pControlMessage::Input(InputEvent::KeyUp { key: "v".into(), modifiers: ctrl }),
                                                });
                                            }
                                            if ui.small_button(t(&lang, "نسخ", "Copy")).clicked() {
                                                ctx.copy_text(item.clone());
                                                sess.clipboard_draft = item;
                                            }
                                        });
                                    });
                                    ui.separator();
                                }
                            }
                        });
                    });
                if !open {
                    sess.show_clipboard_modal = false;
                }
            }

            if sess.show_system_monitor {
                let mut open = true;
                egui::Window::new(ar("📊 إدارة النظام والتطبيقات"))
                    .open(&mut open)
                    .default_size([640.0, 480.0])
                    .resizable(true)
                    .show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            if ui.button(ar("🔄 تحديث")).clicked() {
                                let _ = self.cmd_tx.send(UiCommand::SendControl {
                                    peer_id: active_peer.clone(),
                                    msg: P2pControlMessage::GetSystemStatsRequest,
                                });
                            }
                            ui.add(
                                egui::TextEdit::singleline(&mut sess.process_search_query)
                                    .hint_text(ar("🔍 بحث عن تطبيق أو PID..."))
                                    .desired_width(240.0),
                            );
                        });
                        ui.separator();

                        if let Some(stats) = sess.remote_system_stats.clone() {
                            ui.label(ar(&format!(
                                "الجهاز: {}  |  النظام: {}",
                                stats.hostname, stats.os_name
                            )));
                            ui.label(ar(&format!(
                                "المعالج: {} ({} أنوية)",
                                stats.cpu_name, stats.cpu_cores
                            )));
                            ui.add_space(4.0);

                            let cpu_frac = (stats.cpu_usage_percent / 100.0).clamp(0.0, 1.0);
                            ui.horizontal(|ui| {
                                ui.label(ar(&format!(
                                    "استخدام المعالج: {:.1}%",
                                    stats.cpu_usage_percent
                                )));
                                ui.add(
                                    egui::ProgressBar::new(cpu_frac)
                                        .desired_width(260.0)
                                        .show_percentage(),
                                );
                            });

                            let mem_frac = if stats.ram_total_mb == 0 {
                                0.0
                            } else {
                                (stats.ram_used_mb as f32 / stats.ram_total_mb as f32)
                                    .clamp(0.0, 1.0)
                            };
                            ui.horizontal(|ui| {
                                ui.label(ar(&format!(
                                    "الذاكرة: {} / {} MB",
                                    stats.ram_used_mb, stats.ram_total_mb
                                )));
                                ui.add(
                                    egui::ProgressBar::new(mem_frac)
                                        .desired_width(260.0)
                                        .show_percentage(),
                                );
                            });

                            ui.separator();
                            let query = sess.process_search_query.trim().to_lowercase();
                            let filtered: Vec<_> = stats
                                .processes
                                .iter()
                                .filter(|p| {
                                    query.is_empty()
                                        || p.name.to_lowercase().contains(&query)
                                        || p.pid.to_string().contains(&query)
                                })
                                .collect();
                            ui.label(ar(&format!("التطبيقات المشغلة ({}):", filtered.len())));
                            ui.add_space(4.0);

                            egui::ScrollArea::vertical()
                                .max_height(260.0)
                                .show(ui, |ui| {
                                    for proc in filtered {
                                        ui.horizontal(|ui| {
                                            ui.label(format!("[{}]", proc.pid));
                                            ui.label(&proc.name);
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    let kill_btn = egui::Button::new(
                                                        egui::RichText::new(ar("إنهاء"))
                                                            .color(egui::Color32::WHITE),
                                                    )
                                                    .fill(ANYDESK_RED);
                                                    if ui.add(kill_btn).clicked() {
                                                        let _ = self.cmd_tx.send(
                                                            UiCommand::SendControl {
                                                                peer_id: active_peer.clone(),
                                                                msg: P2pControlMessage::KillProcessRequest {
                                                                    pid: proc.pid,
                                                                },
                                                            },
                                                        );
                                                    }
                                                    ui.label(format!("{} MB", proc.memory_mb));
                                                },
                                            );
                                        });
                                        ui.separator();
                                    }
                                });
                        } else {
                            ui.label(ar("جاري جلب بيانات الجهاز والتطبيقات..."));
                        }
                    });
                if !open {
                    sess.show_system_monitor = false;
                }
            }

            if sess.show_file_transfer_modal {
                let mut open = true;
                egui::Window::new(ar("📁 مدير الملفات"))
                    .open(&mut open)
                    .default_size([720.0, 440.0])
                    .resizable(true)
                    .show(ctx, |ui| {
                        if let Some(prog) = &sess.transfer_progress {
                            let frac = if prog.total == 0 {
                                1.0
                            } else {
                                (prog.transferred as f32 / prog.total as f32).clamp(0.0, 1.0)
                            };
                            let dir_label = if prog.is_upload {
                                ar("جاري الإرسال:")
                            } else {
                                ar("جاري التحميل:")
                            };
                            ui.horizontal(|ui| {
                                ui.label(format!("{dir_label} {}", prog.file_name));
                                ui.add(egui::ProgressBar::new(frac).show_percentage());
                            });
                            ui.separator();
                        }

                        if let Some(msg) = &sess.file_transfer_status {
                            ui.colored_label(ANYDESK_RED, ar(msg));
                            ui.separator();
                        }

                        ui.columns(2, |cols| {
                            cols[0].group(|ui| {
                                ui.horizontal(|ui| {
                                    ui.strong(ar("جهازي"));
                                    if ui.small_button(ar("⬆ للأعلى")).clicked() {
                                        if let Some(parent) = self.local_dir.parent() {
                                            self.local_dir = parent.to_path_buf();
                                            refresh_local = true;
                                        }
                                    }
                                    if ui.small_button("🔄").clicked() {
                                        refresh_local = true;
                                    }
                                });
                                ui.small(self.local_dir.to_string_lossy().as_ref());
                                ui.separator();

                                let mut nav_dir: Option<PathBuf> = None;
                                egui::ScrollArea::vertical()
                                    .id_salt("local_files_scroll")
                                    .max_height(260.0)
                                    .show(ui, |ui| {
                                        for entry in &self.local_entries {
                                            let icon = if entry.is_dir { "📁" } else { "📄" };
                                            let is_sel = self.selected_local_file.as_deref()
                                                == Some(&entry.name);
                                            let label = if entry.is_dir {
                                                format!("{icon} {}", entry.name)
                                            } else {
                                                format!("{icon} {} ({} B)", entry.name, entry.size)
                                            };
                                            if ui.selectable_label(is_sel, label).clicked() {
                                                if entry.is_dir {
                                                    nav_dir = Some(self.local_dir.join(&entry.name));
                                                } else {
                                                    self.selected_local_file =
                                                        Some(entry.name.clone());
                                                }
                                            }
                                        }
                                    });
                                if let Some(next) = nav_dir {
                                    self.local_dir = next;
                                    refresh_local = true;
                                }

                                ui.separator();
                                let can_send = self.selected_local_file.is_some();
                                ui.horizontal(|ui| {
                                    if ui
                                        .add_enabled(
                                            can_send,
                                            egui::Button::new(ar("📤 إرسال إلى الجهاز البعيد")),
                                        )
                                        .clicked()
                                    {
                                        if let Some(name) = &self.selected_local_file {
                                            let local_path = self.local_dir.join(name);
                                            let _ = self.cmd_tx.send(UiCommand::UploadFile {
                                                peer_id: active_peer.clone(),
                                                local_path,
                                            });
                                        }
                                    }
                                    if self.storage.remote_printer_enabled
                                        && ui
                                            .add_enabled(
                                                can_send,
                                                egui::Button::new(ar("📄 طباعة عن بُعد")),
                                            )
                                            .clicked()
                                    {
                                        if let Some(name) = &self.selected_local_file {
                                            let local_path = self.local_dir.join(name);
                                            if let Ok(data) = std::fs::read(&local_path) {
                                                let _ = self.cmd_tx.send(UiCommand::SendControl {
                                                    peer_id: active_peer.clone(),
                                                    msg: P2pControlMessage::PrintFileRequest {
                                                        file_name: name.clone(),
                                                        data,
                                                    },
                                                });
                                            }
                                        }
                                    }
                                });
                            });

                            cols[1].group(|ui| {
                                ui.horizontal(|ui| {
                                    ui.strong(ar("الجهاز البعيد"));
                                    if ui.small_button(ar("⬆ للأعلى")).clicked() {
                                        let cur = PathBuf::from(&sess.remote_dir);
                                        if let Some(parent) = cur.parent() {
                                            let next = parent.to_string_lossy().to_string();
                                            let _ = self.cmd_tx.send(UiCommand::SendControl {
                                                peer_id: active_peer.clone(),
                                                msg: P2pControlMessage::ListDirRequest { path: next },
                                            });
                                        }
                                    }
                                    if ui.small_button("🔄").clicked() {
                                        let _ = self.cmd_tx.send(UiCommand::SendControl {
                                            peer_id: active_peer.clone(),
                                            msg: P2pControlMessage::ListDirRequest {
                                                path: sess.remote_dir.clone(),
                                            },
                                        });
                                    }
                                });
                                ui.small(&sess.remote_dir);
                                ui.separator();

                                let mut nav_remote: Option<String> = None;
                                egui::ScrollArea::vertical()
                                    .id_salt("remote_files_scroll")
                                    .max_height(260.0)
                                    .show(ui, |ui| {
                                        for entry in &sess.remote_entries {
                                            let icon = if entry.is_dir { "📁" } else { "📄" };
                                            let is_sel = sess.selected_remote_file.as_deref()
                                                == Some(&entry.name);
                                            let label = if entry.is_dir {
                                                format!("{icon} {}", entry.name)
                                            } else {
                                                format!("{icon} {} ({} B)", entry.name, entry.size)
                                            };
                                            if ui.selectable_label(is_sel, label).clicked() {
                                                if entry.is_dir {
                                                    let joined = PathBuf::from(&sess.remote_dir)
                                                        .join(&entry.name);
                                                    nav_remote =
                                                        Some(joined.to_string_lossy().to_string());
                                                } else {
                                                    sess.selected_remote_file =
                                                        Some(entry.name.clone());
                                                }
                                            }
                                        }
                                    });
                                if let Some(next) = nav_remote {
                                    let _ = self.cmd_tx.send(UiCommand::SendControl {
                                        peer_id: active_peer.clone(),
                                        msg: P2pControlMessage::ListDirRequest { path: next },
                                    });
                                }

                                ui.separator();
                                let can_dl = sess.selected_remote_file.is_some();
                                if ui
                                    .add_enabled(can_dl, egui::Button::new(ar("📥 تحميل إلى جهازي")))
                                    .clicked()
                                {
                                    if let Some(name) = &sess.selected_remote_file {
                                        let full = PathBuf::from(&sess.remote_dir).join(name);
                                        let _ = self.cmd_tx.send(UiCommand::SendControl {
                                            peer_id: active_peer.clone(),
                                            msg: P2pControlMessage::DownloadFileRequest {
                                                path: full.to_string_lossy().to_string(),
                                            },
                                        });
                                    }
                                }
                            });
                        });
                    });
                if !open {
                    if let Some(s) = self.sessions.get_mut(&active_peer) {
                        s.show_file_transfer_modal = false;
                    }
                }
            }
        }
        if refresh_local {
            self.refresh_local_dir();
        }

        // 8. Headless Terminal Modal
        if let ActiveTab::Session(active_peer) = self.active_tab.clone() {
            let term_open = self
                .sessions
                .get(&active_peer)
                .map(|s| s.show_terminal_modal)
                .unwrap_or(false);
            if term_open {
                let mut open = true;
                egui::Window::new(ar("💻 الطرفية الصامتة (Headless Terminal)"))
                    .open(&mut open)
                    .resizable(true)
                    .default_size([560.0, 380.0])
                    .show(ctx, |ui| {
                        if let Some(sess) = self.sessions.get_mut(&active_peer) {
                            ui.horizontal(|ui| {
                                if ui.checkbox(&mut sess.video_paused, ar("إيقاف بث الفيديو (توفير الشبكة)")).changed() {
                                    let _ = self.cmd_tx.send(UiCommand::SendControl {
                                        peer_id: active_peer.clone(),
                                        msg: P2pControlMessage::SetVideoPaused { paused: sess.video_paused },
                                    });
                                }
                                if ui.button(ar("مسح السجل")).clicked() {
                                    sess.terminal_history.clear();
                                }
                            });
                            ui.separator();
                            egui::ScrollArea::vertical()
                                .max_height(250.0)
                                .stick_to_bottom(true)
                                .show(ui, |ui| {
                                    for line in &sess.terminal_history {
                                        ui.monospace(line);
                                    }
                                });
                            ui.separator();
                            ui.horizontal(|ui| {
                                let resp = ui.add(
                                    egui::TextEdit::singleline(&mut sess.terminal_input)
                                        .desired_width(ui.available_width() - 80.0)
                                        .hint_text(ar("أدخل أمر PowerShell / Shell...")),
                                );
                                let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                if (ui.button(ar("تنفيذ")).clicked() || enter) && !sess.terminal_input.trim().is_empty() {
                                    let cmd = sess.terminal_input.trim().to_string();
                                    sess.terminal_history.push(format!("> {cmd}"));
                                    sess.terminal_input.clear();
                                    let _ = self.cmd_tx.send(UiCommand::SendControl {
                                        peer_id: active_peer.clone(),
                                        msg: P2pControlMessage::TerminalExecRequest { command: cmd },
                                    });
                                }
                            });
                        }
                    });
                if !open {
                    if let Some(s) = self.sessions.get_mut(&active_peer) {
                        s.show_terminal_modal = false;
                    }
                }
            }
        }
    }

    pub(crate) fn render_toast(&mut self, ctx: &egui::Context) {
        if self.status_banner != self.last_seen_banner {
            self.last_seen_banner = self.status_banner.clone();
            self.status_banner_at = self.status_banner.as_ref().map(|_| Instant::now());
        }

        let Some(msg) = self.status_banner.clone() else {
            return;
        };

        if let Some(at) = self.status_banner_at {
            if at.elapsed() >= Duration::from_millis(3500) {
                self.status_banner = None;
                self.status_banner_at = None;
                self.last_seen_banner = None;
                return;
            }
            ctx.request_repaint_after(Duration::from_millis(250));
        }

        let (bg, border, fg) = if self.storage.dark_mode {
            (
                egui::Color32::from_rgb(42, 45, 54),
                egui::Color32::from_rgb(239, 68, 59),
                egui::Color32::from_rgb(244, 245, 248),
            )
        } else {
            (
                egui::Color32::from_rgb(255, 250, 249),
                egui::Color32::from_rgb(239, 68, 59),
                egui::Color32::from_rgb(38, 40, 46),
            )
        };

        let mut close_clicked = false;
        egui::Area::new(egui::Id::new("desklink_toast"))
            .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -24.0])
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(bg)
                    .stroke(egui::Stroke::new(1.25_f32, border))
                    .rounding(egui::Rounding::same(8.0))
                    .shadow(egui::epaint::Shadow {
                        offset: egui::vec2(0.0, 4.0),
                        blur: 12.0,
                        spread: 0.0,
                        color: egui::Color32::from_black_alpha(45),
                    })
                    .inner_margin(egui::Margin::symmetric(16.0, 10.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new("×").size(15.0).color(ANYDESK_RED),
                                    )
                                    .frame(false),
                                )
                                .clicked()
                            {
                                close_clicked = true;
                            }
                            ui.add_space(6.0);
                            ui.label(egui::RichText::new(ar(&msg)).size(14.0).color(fg));
                        });
                    });
            });

        if close_clicked {
            self.status_banner = None;
            self.status_banner_at = None;
            self.last_seen_banner = None;
        }
    }
}
