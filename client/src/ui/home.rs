use crate::address_book::AddressBookEntry;
use crate::app::{is_installed_in_local_appdata, ActiveTab, DeskLinkApp, HomeFilter, ViewLayout};
use crate::arabic::{ar, tr};
use crate::audit_log::SessionAuditLog;
use crate::bridge::{ServerStatus, UiCommand};
use crate::net_auto::{build_invite_link, open_url_in_browser};
use crate::settings_ui::SettingsSection;
use crate::storage::SavedSession;
use crate::ui::theme::{ANYDESK_RED, CARD_PALETTE, STATUS_GREEN, STATUS_RED, STATUS_YELLOW};
use common::DeviceId;
use eframe::egui;

impl DeskLinkApp {
    pub(crate) fn render_home_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let is_dark = ui.visuals().dark_mode;
        let card_bg = if is_dark {
            egui::Color32::from_rgb(38, 38, 42)
        } else {
            egui::Color32::WHITE
        };
        let card_border = if is_dark {
            egui::Color32::from_rgb(65, 65, 72)
        } else {
            egui::Color32::from_rgb(225, 226, 230)
        };
        let installed = is_installed_in_local_appdata();

        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.add_space(16.0);

            // 1. Centered "Your Address" & Network Hero Card
            let hero_w = (ui.available_width() - 32.0).clamp(320.0, 680.0);
            ui.vertical_centered(|ui| {
                egui::Frame::none()
                    .fill(card_bg)
                    .stroke(egui::Stroke::new(1.0_f32, card_border))
                    .rounding(egui::Rounding::same(10.0))
                    .inner_margin(egui::Margin::symmetric(20.0, 14.0))
                    .show(ui, |ui| {
                        ui.set_width(hero_w);
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(tr(
                                    &self.storage.language,
                                    "عنوان جهازك",
                                    "Your Address",
                                ))
                                .size(14.0)
                                .color(egui::Color32::GRAY),
                            );
                            ui.add_space(10.0);

                            if let ServerStatus::Connected(id) = &self.server_status {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new(id.formatted())
                                                .size(32.0)
                                                .strong()
                                                .color(ANYDESK_RED),
                                        )
                                        .frame(false),
                                    )
                                    .on_hover_text(ar("انقر لنسخ المعرف"))
                                    .clicked()
                                {
                                    ctx.copy_text(id.as_str().to_string());
                                    self.status_banner = Some("تم نسخ رقم المعرف إلى الحافظة".into());
                                }
                            } else {
                                ui.label(
                                    egui::RichText::new("--- --- ---")
                                        .size(32.0)
                                        .strong()
                                        .color(egui::Color32::GRAY),
                                );
                            }

                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let invite_btn = egui::Button::new(
                                    egui::RichText::new(tr(&self.storage.language, "🔗 دعوة", "Invite"))
                                        .color(ANYDESK_RED)
                                        .size(12.5),
                                )
                                .fill(egui::Color32::TRANSPARENT)
                                .stroke(egui::Stroke::new(1.0_f32, ANYDESK_RED))
                                .rounding(egui::Rounding::same(6.0))
                                .min_size(egui::vec2(72.0, 28.0));
                                if ui.add(invite_btn).clicked() {
                                    if let ServerStatus::Connected(id) = &self.server_status {
                                        let link = build_invite_link(id, &self.network_endpoints);
                                        ctx.copy_text(link);
                                        self.status_banner = Some("تم نسخ رابط الدعوة السريع إلى الحافظة".into());
                                    }
                                }

                                if ui
                                    .add(
                                        egui::Button::new(ar("🔒 الأمان"))
                                            .rounding(egui::Rounding::same(6.0))
                                            .min_size(egui::vec2(68.0, 28.0)),
                                    )
                                    .on_hover_text(ar("إعدادات الأمان وكلمة المرور"))
                                    .clicked()
                                {
                                    self.new_unattended_password.clear();
                                    self.show_password_modal = true;
                                }
                            });
                        });

                        ui.add_space(8.0);
                        ui.separator();
                        ui.add_space(6.0);

                        ui.horizontal_wrapped(|ui| {
                            let (srv_col, srv_txt) = match &self.server_status {
                                ServerStatus::Connected(_) => (STATUS_GREEN, "● الخادم: متصل"),
                                ServerStatus::Connecting => (STATUS_YELLOW, "● الخادم: جاري الاتصال..."),
                                ServerStatus::Disconnected => (STATUS_RED, "● الخادم: غير متصل"),
                            };
                            ui.colored_label(srv_col, ar(srv_txt));
                            ui.separator();

                            if self.network_endpoints.tailscale_running {
                                let ts_ip = self
                                    .network_endpoints
                                    .tailscale_ip
                                    .as_deref()
                                    .unwrap_or("100.x.x.x");
                                ui.colored_label(
                                    STATUS_GREEN,
                                    ar(&format!("● Tailscale: متصل ({ts_ip})")),
                                );
                                if ui
                                    .add(
                                        egui::Button::new(ar("نسخ عنوان الاتصال"))
                                            .rounding(egui::Rounding::same(6.0)),
                                    )
                                    .clicked()
                                {
                                    if let ServerStatus::Connected(id) = &self.server_status {
                                        let link = build_invite_link(id, &self.network_endpoints);
                                        ctx.copy_text(link);
                                        self.status_banner = Some("تم نسخ عنوان الاتصال السريع إلى الحافظة".into());
                                    } else {
                                        ctx.copy_text(ts_ip.to_string());
                                        self.status_banner = Some(format!("تم نسخ عنوان Tailscale: {ts_ip}"));
                                    }
                                }
                            } else {
                                ui.colored_label(
                                    egui::Color32::GRAY,
                                    ar("● Tailscale: غير متصل"),
                                );
                                let lbl = if self.tailscale_connecting {
                                    ar("جاري ربط Tailscale...")
                                } else {
                                    ar("ربط Tailscale تلقائياً")
                                };
                                if ui
                                    .add_enabled(
                                        !self.tailscale_connecting,
                                        egui::Button::new(lbl).rounding(egui::Rounding::same(6.0)),
                                    )
                                    .clicked()
                                {
                                    self.tailscale_connecting = true;
                                    let _ = self.cmd_tx.send(UiCommand::ConnectTailscaleOneClick);
                                }
                            }

                            if let Some(web_ip) = self
                                .network_endpoints
                                .tailscale_ip
                                .as_deref()
                                .or(self.network_endpoints.lan_ip.as_deref())
                            {
                                let pwa_url = format!("http://{web_ip}:9000");
                                ui.separator();
                                ui.label(ar(&format!("📱 واجهة الهاتف: {pwa_url}")));
                                if ui
                                    .add(
                                        egui::Button::new(ar("نسخ رابط الهاتف"))
                                            .rounding(egui::Rounding::same(6.0)),
                                    )
                                    .clicked()
                                {
                                    ctx.copy_text(pwa_url.clone());
                                    self.status_banner = Some(format!("تم نسخ رابط الهاتف: {pwa_url}"));
                                }
                                if ui
                                    .add(
                                        egui::Button::new(ar("فتح PWA"))
                                            .rounding(egui::Rounding::same(6.0)),
                                    )
                                    .clicked()
                                {
                                    open_url_in_browser(&pwa_url);
                                }
                            }
                            if ui
                                .add(egui::Button::new("↻").rounding(egui::Rounding::same(6.0)))
                                .on_hover_text(ar("إعادة فحص الشبكة وTailscale"))
                                .clicked()
                            {
                                let _ = self.cmd_tx.send(UiCommand::RefreshNetworkEndpoints);
                            }
                        });
                    });
            });

            ui.add_space(16.0);

            // 2. Navigation Filter Bar + Grid/List Toggle
            ui.horizontal(|ui| {
                for (filter, ar_lbl, en_lbl) in [
                    (HomeFilter::All, "الكل", "All"),
                    (HomeFilter::Favorites, "المفضلة", "Favorites"),
                    (HomeFilter::Recent, "الجلسات الأخيرة", "Recent Sessions"),
                    (HomeFilter::Discovered, "الأجهزة المكتشفة", "Discovered"),
                ] {
                    let selected = self.home_filter == filter;
                    let lbl = tr(&self.storage.language, ar_lbl, en_lbl);
                    let text = if selected {
                        egui::RichText::new(lbl)
                            .color(ANYDESK_RED)
                            .strong()
                            .size(13.5)
                    } else {
                        egui::RichText::new(lbl)
                            .color(egui::Color32::GRAY)
                            .size(13.5)
                    };
                    if ui.add(egui::Button::new(text).frame(false)).clicked() {
                        self.home_filter = filter;
                    }
                    ui.add_space(14.0);
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .small_button(ar("📋 تصدير سجل الجلسات (CSV)"))
                        .on_hover_text(ar("حفظ سجل الجلسات كملف CSV على سطح المكتب"))
                        .clicked()
                    {
                        let csv_path = SessionAuditLog::default_csv_export_path();
                        match self.audit_log.export_csv(&csv_path) {
                            Ok(()) => {
                                self.status_banner = Some(format!(
                                    "تم تصدير سجل الجلسات ({} سجل) إلى: {}",
                                    self.audit_log.entries.len(),
                                    csv_path.display()
                                ));
                            }
                            Err(err) => {
                                self.status_banner = Some(err);
                            }
                        }
                    }
                    if ui
                        .selectable_label(self.view_layout == ViewLayout::List, "☰")
                        .on_hover_text(ar("عرض قائمة"))
                        .clicked()
                    {
                        self.view_layout = ViewLayout::List;
                    }
                    if ui
                        .selectable_label(self.view_layout == ViewLayout::Grid, "⊞")
                        .on_hover_text(ar("عرض بطاقات"))
                        .clicked()
                    {
                        self.view_layout = ViewLayout::Grid;
                    }
                    ui.add_space(6.0);
                    if !self.home_search_query.is_empty()
                        && ui
                            .small_button("×")
                            .on_hover_text(ar("مسح البحث"))
                            .clicked()
                    {
                        self.home_search_query.clear();
                    }
                    ui.add(
                        egui::TextEdit::singleline(&mut self.home_search_query)
                            .desired_width(170.0)
                            .hint_text(ar("🔍 بحث بالاسم أو المعرف...")),
                    );
                });
            });

            ui.separator();
            ui.add_space(8.0);

            // 3. Status & Install Banner Cards (matching AnyDesk News/Status row)
            if self.home_filter == HomeFilter::All {
                ui.horizontal_top(|ui| {
                    let tile_h = 128.0_f32;
                    // Red Action Card: Install DeskLink (or Security & Permissions if installed)
                    egui::Frame::none()
                        .fill(ANYDESK_RED)
                        .rounding(egui::Rounding::same(3.0))
                        .inner_margin(egui::Margin::same(14.0))
                        .show(ui, |ui| {
                            ui.set_min_size(egui::vec2(210.0, tile_h - 28.0));
                            ui.set_max_size(egui::vec2(210.0, tile_h - 28.0));
                            ui.vertical(|ui| {
                                if !installed {
                                    ui.strong(
                                        egui::RichText::new(ar("تثبيت البرنامج"))
                                            .color(egui::Color32::WHITE)
                                            .size(15.0),
                                    );
                                    ui.add_space(6.0);
                                    ui.label(
                                        egui::RichText::new(ar(
                                            "تثبيت فعلي مع اختصارات النظام\nوتسجيل في برامج ويندوز.",
                                        ))
                                        .color(egui::Color32::from_rgb(255, 225, 222))
                                        .size(11.5),
                                    );
                                    ui.add_space(12.0);
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new(ar("تثبيت الآن"))
                                                    .color(egui::Color32::WHITE)
                                                    .underline()
                                                    .size(12.0),
                                            )
                                            .frame(false),
                                        )
                                        .clicked()
                                    {
                                        self.show_install_modal = true;
                                    }
                                } else {
                                    ui.strong(
                                        egui::RichText::new(ar("الأمان والصلاحيات"))
                                            .color(egui::Color32::WHITE)
                                            .size(15.0),
                                    );
                                    ui.add_space(6.0);
                                    ui.label(
                                        egui::RichText::new(ar(
                                            "كلمة مرور الوصول الدائم\nوصلاحيات التحكم في الجهاز.",
                                        ))
                                        .color(egui::Color32::from_rgb(255, 225, 222))
                                        .size(11.5),
                                    );
                                    ui.add_space(10.0);
                                    ui.horizontal(|ui| {
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new(ar("كلمة المرور"))
                                                        .color(egui::Color32::WHITE)
                                                        .underline()
                                                        .size(11.5),
                                                )
                                                .frame(false),
                                            )
                                            .clicked()
                                        {
                                            self.new_unattended_password.clear();
                                            self.show_password_modal = true;
                                        }
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new(ar("الصلاحيات"))
                                                        .color(egui::Color32::WHITE)
                                                        .underline()
                                                        .size(11.5),
                                                )
                                                .frame(false),
                                            )
                                            .clicked()
                                        {
                                            self.show_permissions_modal = true;
                                        }
                                    });
                                }
                            });
                        });

                    ui.add_space(10.0);

                    // White Bordered Card: DeskLink Status
                    egui::Frame::none()
                        .fill(card_bg)
                        .stroke(egui::Stroke::new(1.0_f32, card_border))
                        .rounding(egui::Rounding::same(3.0))
                        .inner_margin(egui::Margin::same(14.0))
                        .show(ui, |ui| {
                            ui.set_min_size(egui::vec2(230.0, tile_h - 28.0));
                            ui.set_max_size(egui::vec2(230.0, tile_h - 28.0));
                            ui.vertical(|ui| {
                                ui.strong(
                                    egui::RichText::new(tr(
                                        &self.storage.language,
                                        "حالة البرنامج",
                                        "DeskLink Status",
                                    ))
                                    .size(15.0),
                                );
                                ui.add_space(6.0);
                                let status_line = match &self.server_status {
                                    ServerStatus::Connected(_) => {
                                        ar("متصل وجاهز لاستقبال الجلسات")
                                    }
                                    ServerStatus::Connecting => ar("جاري الاتصال بالخادم..."),
                                    ServerStatus::Disconnected => ar("غير متصل بالخادم"),
                                };
                                ui.small(status_line);
                                ui.add_space(10.0);
                                ui.horizontal(|ui| {
                                    if installed
                                        && ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new(ar("إدارة التثبيت"))
                                                        .color(ANYDESK_RED)
                                                        .underline()
                                                        .size(11.5),
                                                )
                                                .frame(false),
                                            )
                                            .clicked()
                                    {
                                        self.show_install_modal = true;
                                    }
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new(ar("الترخيص"))
                                                    .color(ANYDESK_RED)
                                                    .underline()
                                                    .size(11.5),
                                            )
                                            .frame(false),
                                        )
                                        .clicked()
                                    {
                                        self.settings_section = SettingsSection::LicenseKey;
                                        self.active_tab = ActiveTab::Settings;
                                    }
                                });
                            });
                        });
                });

                ui.add_space(16.0);
            }

            // 4. Filtered Sessions & Discovered LAN Peers
            let can_connect = matches!(self.server_status, ServerStatus::Connected(_));
            let is_connected = matches!(self.server_status, ServerStatus::Connected(_));

            if self.home_filter == HomeFilter::Discovered {
                if self.discovered_peers.is_empty() {
                    ui.add_space(24.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            egui::RichText::new(ar("لم يتم اكتشاف أجهزة أخرى على الشبكة المحلية بعد..."))
                                .color(egui::Color32::GRAY)
                                .size(14.0),
                        );
                    });
                } else {
                    let discovered_list = self.discovered_peers.clone();
                    let cols = ((ui.available_width() / 230.0).floor() as usize).clamp(2, 4);
                    egui::Grid::new("discovered_cards_grid")
                        .num_columns(cols)
                        .spacing([14.0, 14.0])
                        .show(ui, |ui| {
                            for (idx, (pid, pname, addr)) in discovered_list.iter().enumerate() {
                                let fake_sess = SavedSession {
                                    id: pid.clone(),
                                    name: format!("{pname} ({})", addr.ip()),
                                    notes: String::new(),
                                    favorite: false,
                                    last_connected_unix: 0,
                                };
                                self.render_colored_card(
                                    ui,
                                    &fake_sess,
                                    CARD_PALETTE[idx % CARD_PALETTE.len()],
                                    true,
                                    can_connect,
                                );
                                if (idx + 1) % cols == 0 {
                                    ui.end_row();
                                }
                            }
                        });
                }
                return;
            }

            let q = self.home_search_query.trim().to_lowercase();
            let filtered: Vec<SavedSession> = self
                .storage
                .sessions
                .iter()
                .filter(|s| match self.home_filter {
                    HomeFilter::All | HomeFilter::Recent => true,
                    HomeFilter::Favorites => s.favorite,
                    HomeFilter::Discovered => false,
                })
                .filter(|s| {
                    q.is_empty()
                        || s.name.to_lowercase().contains(&q)
                        || s.id.as_str().contains(&q)
                        || s.notes.to_lowercase().contains(&q)
                })
                .cloned()
                .collect();

            if filtered.is_empty() {
                ui.add_space(24.0);
                ui.vertical_centered(|ui| {
                    let empty_msg = match self.home_filter {
                        HomeFilter::Favorites => "لا توجد أجهزة مفضلة بعد. اضغط على النجمة لإضافة جهاز.",
                        HomeFilter::Discovered => "",
                        HomeFilter::All | HomeFilter::Recent => {
                            "لا توجد جلسات محفوظة بعد. أدخل معرف الجهاز في الشريط العلوي للاتصال."
                        }
                    };
                    ui.label(
                        egui::RichText::new(ar(empty_msg))
                            .color(egui::Color32::GRAY)
                            .size(14.0),
                    );
                });
                return;
            }

            let effective_layout = if self.storage.show_thumbnails {
                self.view_layout
            } else {
                ViewLayout::List
            };

            match effective_layout {
                ViewLayout::Grid => {
                    let cols = ((ui.available_width() / 230.0).floor() as usize).clamp(2, 4);
                    egui::Grid::new("anydesk_cards_grid")
                        .num_columns(cols)
                        .spacing([14.0, 14.0])
                        .show(ui, |ui| {
                            for (idx, sess) in filtered.iter().enumerate() {
                                self.render_colored_card(
                                    ui,
                                    sess,
                                    CARD_PALETTE[idx % CARD_PALETTE.len()],
                                    is_connected,
                                    can_connect,
                                );
                                if (idx + 1) % cols == 0 {
                                    ui.end_row();
                                }
                            }
                        });
                }
                ViewLayout::List => {
                    for sess in &filtered {
                        ui.horizontal(|ui| {
                            let star = if sess.favorite { "★" } else { "☆" };
                            if ui.small_button(star).clicked() {
                                self.storage.toggle_favorite(&sess.id);
                            }
                            ui.label("🖥");
                            ui.strong(&sess.name);
                            ui.label(
                                egui::RichText::new(sess.id.formatted()).color(ANYDESK_RED),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.small_button("✕").clicked() {
                                        self.storage.remove_session(&sess.id);
                                    }
                                    if ui
                                        .add_enabled(can_connect, egui::Button::new(ar("اتصال")))
                                        .clicked()
                                    {
                                        self.remote_id_input = sess.id.as_str().to_string();
                                        self.connect_to_id(sess.id.clone(), None);
                                    }
                                },
                            );
                        });
                        ui.separator();
                    }
                }
            }

            // 5. Address Book & Favorite Groups
            ui.add_space(18.0);
            ui.separator();
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.strong(egui::RichText::new(ar("📒 دفتر العناوين والأجهزة المفضلة")).size(15.5));
                ui.add_space(8.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.ab_search_query)
                        .desired_width(210.0)
                        .hint_text(ar("🔍 بحث في دفتر العناوين...")),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .small_button(ar("📋 تصدير سجل الجلسات (CSV)"))
                        .on_hover_text(ar("حفظ سجل الجلسات كملف CSV على سطح المكتب"))
                        .clicked()
                    {
                        let csv_path = SessionAuditLog::default_csv_export_path();
                        match self.audit_log.export_csv(&csv_path) {
                            Ok(()) => {
                                self.status_banner = Some(format!(
                                    "تم تصدير سجل الجلسات ({} سجل) إلى: {}",
                                    self.audit_log.entries.len(),
                                    csv_path.display()
                                ));
                            }
                            Err(err) => {
                                self.status_banner = Some(err);
                            }
                        }
                    }
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(ar("+ إضافة جهاز"))
                                    .color(egui::Color32::WHITE),
                            )
                            .fill(ANYDESK_RED)
                            .rounding(egui::Rounding::same(6.0)),
                        )
                        .clicked()
                    {
                        self.ab_edit_id.clear();
                        self.ab_edit_alias.clear();
                        self.ab_edit_group = "عام".to_string();
                        self.ab_edit_notes.clear();
                        self.ab_edit_fav = true;
                        self.show_ab_modal = true;
                    }
                });
            });
            ui.add_space(6.0);
            let groups = self.address_book.groups();
            if !groups.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .selectable_label(self.ab_group_filter.is_none(), ar("الكل"))
                        .clicked()
                    {
                        self.ab_group_filter = None;
                    }
                    for g in groups {
                        let active = self.ab_group_filter.as_deref() == Some(g.as_str());
                        if ui.selectable_label(active, ar(&g)).clicked() {
                            self.ab_group_filter = Some(g);
                        }
                    }
                });
                ui.add_space(6.0);
            }
            let ab_items: Vec<AddressBookEntry> = self
                .address_book
                .search(&self.ab_search_query, self.ab_group_filter.as_deref())
                .into_iter()
                .cloned()
                .collect();
            if ab_items.is_empty() {
                ui.small(
                    egui::RichText::new(ar("لا توجد أجهزة محفوظة في دفتر العناوين بعد — اضغط «+ إضافة جهاز»."))
                        .color(egui::Color32::GRAY),
                );
            } else {
                let cols = ((ui.available_width() / 250.0).floor() as usize).clamp(1, 3);
                let mut ab_delete: Option<DeviceId> = None;
                let mut ab_edit_item: Option<AddressBookEntry> = None;
                let mut ab_connect: Option<DeviceId> = None;
                egui::Grid::new("address_book_grid")
                    .num_columns(cols)
                    .spacing([12.0, 12.0])
                    .show(ui, |ui| {
                        for (idx, entry) in ab_items.iter().enumerate() {
                            egui::Frame::none()
                                .fill(card_bg)
                                .stroke(egui::Stroke::new(1.0_f32, card_border))
                                .rounding(egui::Rounding::same(8.0))
                                .inner_margin(egui::Margin::same(12.0))
                                .show(ui, |ui| {
                                    ui.set_min_width(230.0);
                                    ui.horizontal(|ui| {
                                        let star = if entry.is_favorite { "★" } else { "☆" };
                                        ui.colored_label(
                                            if entry.is_favorite {
                                                egui::Color32::from_rgb(245, 180, 40)
                                            } else {
                                                egui::Color32::GRAY
                                            },
                                            star,
                                        );
                                        ui.strong(ar(&entry.alias));
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.small(ar(&format!("[{}]", entry.group)));
                                            },
                                        );
                                    });
                                    ui.label(
                                        egui::RichText::new(entry.peer_id.formatted())
                                            .color(ANYDESK_RED)
                                            .strong(),
                                    );
                                    if !entry.notes.trim().is_empty() {
                                        ui.small(ar(&entry.notes));
                                    }
                                    ui.add_space(6.0);
                                    ui.horizontal(|ui| {
                                        if ui
                                            .add_enabled(
                                                can_connect,
                                                egui::Button::new(
                                                    egui::RichText::new(ar("⚡ اتصال"))
                                                        .color(egui::Color32::WHITE),
                                                )
                                                .fill(ANYDESK_RED),
                                            )
                                            .clicked()
                                        {
                                            ab_connect = Some(entry.peer_id.clone());
                                        }
                                        if ui.small_button(ar("تعديل")).clicked() {
                                            ab_edit_item = Some(entry.clone());
                                        }
                                        if ui.small_button(ar("حذف")).clicked() {
                                            ab_delete = Some(entry.peer_id.clone());
                                        }
                                    });
                                });
                            if (idx + 1) % cols == 0 {
                                ui.end_row();
                            }
                        }
                    });
                if let Some(pid) = ab_delete {
                    self.address_book.remove(&pid);
                    self.address_book.save();
                }
                if let Some(item) = ab_edit_item {
                    self.ab_edit_id = item.peer_id.as_str().to_string();
                    self.ab_edit_alias = item.alias;
                    self.ab_edit_group = item.group;
                    self.ab_edit_notes = item.notes;
                    self.ab_edit_fav = item.is_favorite;
                    self.show_ab_modal = true;
                }
                if let Some(pid) = ab_connect {
                    self.remote_id_input = pid.as_str().to_string();
                    self.connect_to_id(pid, None);
                }
            }
        });
    }

    fn render_colored_card(
        &mut self,
        ui: &mut egui::Ui,
        sess: &SavedSession,
        bg_color: egui::Color32,
        is_connected: bool,
        can_connect: bool,
    ) {
        let footer_bg = egui::Color32::from_rgba_unmultiplied(0, 0, 0, 48);

        let card_w = 220.0_f32;
        let card_h = 140.0_f32;

        egui::Frame::none()
            .fill(bg_color)
            .rounding(egui::Rounding::same(6.0))
            .show(ui, |ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(card_w, card_h),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_min_size(egui::vec2(card_w, card_h));
                        ui.set_max_size(egui::vec2(card_w, card_h));

                        // Top row: status dot (left) + favorite star (right)
                        egui::Frame::none()
                            .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                            .show(ui, |ui| {
                                ui.set_width(card_w - 20.0);
                                ui.horizontal(|ui| {
                                    let dot = if is_connected {
                                        STATUS_GREEN
                                    } else {
                                        STATUS_RED
                                    };
                                    ui.colored_label(dot, "●");

                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let star = if sess.favorite { "★" } else { "☆" };
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        egui::RichText::new(star)
                                                            .color(egui::Color32::WHITE)
                                                            .size(16.0),
                                                    )
                                                    .frame(false),
                                                )
                                                .clicked()
                                            {
                                                self.storage.toggle_favorite(&sess.id);
                                            }
                                        },
                                    );
                                });
                            });

                        // Clickable middle area (click or double-click) to quick-connect
                        let mid_resp = ui
                            .allocate_response(egui::vec2(card_w, 46.0), egui::Sense::click())
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        if (mid_resp.double_clicked() || mid_resp.clicked()) && can_connect {
                            self.remote_id_input = sess.id.as_str().to_string();
                            self.connect_to_id(sess.id.clone(), None);
                        }
                        if !sess.notes.is_empty() {
                            mid_resp.on_hover_text(ar(&sess.notes));
                        }

                        // Bottom footer strip: full card width
                        egui::Frame::none()
                            .fill(footer_bg)
                            .rounding(egui::Rounding {
                                nw: 0.0,
                                ne: 0.0,
                                sw: 6.0,
                                se: 6.0,
                            })
                            .inner_margin(egui::Margin::symmetric(10.0, 7.0))
                            .show(ui, |ui| {
                                ui.set_width(card_w - 20.0);
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        ui.set_max_width(card_w - 60.0);
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(ar(&sess.name))
                                                    .color(egui::Color32::WHITE)
                                                    .strong()
                                                    .size(13.0),
                                            )
                                            .truncate(),
                                        );
                                        ui.label(
                                            egui::RichText::new(sess.id.formatted())
                                                .color(egui::Color32::from_white_alpha(220))
                                                .size(12.0),
                                        );
                                    });

                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.menu_button(
                                                egui::RichText::new("...")
                                                    .color(egui::Color32::WHITE)
                                                    .strong()
                                                    .size(14.0),
                                                |ui| {
                                            if ui
                                                .add_enabled(
                                                    can_connect,
                                                    egui::Button::new(ar("اتصال")),
                                                )
                                                .clicked()
                                            {
                                                self.remote_id_input =
                                                    sess.id.as_str().to_string();
                                                self.connect_to_id(sess.id.clone(), None);
                                                ui.close_menu();
                                            }
                                            if ui
                                                .add_enabled(
                                                    can_connect,
                                                    egui::Button::new(ar("اتصال بكلمة مرور")),
                                                )
                                                .clicked()
                                            {
                                                self.connect_pw_target = Some(sess.id.clone());
                                                self.connect_pw_input.clear();
                                                ui.close_menu();
                                            }
                                            if ui.button(ar("تعديل الاسم والملاحظات")).clicked() {
                                                self.rename_target = Some(sess.id.clone());
                                                self.rename_input = sess.name.clone();
                                                self.rename_notes_input = sess.notes.clone();
                                                ui.close_menu();
                                            }
                                            if ui.button(ar("حذف")).clicked() {
                                                self.storage.remove_session(&sess.id);
                                                ui.close_menu();
                                            }
                                        },
                                    );
                                },
                            );
                        });
                    });
                });
            });
    }

}
