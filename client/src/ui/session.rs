use crate::app::{
    mark_ui_stage, ActiveTab, DeskLinkApp, KeyboardLayoutMode, MonitorViewMode, ScaleMode,
    ToolbarMenu, WhiteboardStroke, WhiteboardTool,
};
use crate::arabic::ar;
use crate::bridge::{SessionRole, UiCommand};
use crate::i18n::{l, t};
use crate::ui::theme::{build_annotation_points, egui_key_name, ANYDESK_RED, STATUS_GREEN, STATUS_RED, STATUS_YELLOW};
use crate::webrtc_peer::TransportKind;
use common::{DeviceId, InputEvent, Modifiers, MouseButton, P2pControlMessage, StreamQuality};
use eframe::egui;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

impl DeskLinkApp {
    pub(crate) fn render_session_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, peer_id: DeviceId) {
        mark_ui_stage(40);
        let Some(sess_snapshot) = self.sessions.get(&peer_id).map(|s| {
            (
                s.role,
                s.permissions.clone(),
                s.transport_kind,
                s.viewer_input_enabled,
                s.scale_mode,
                s.stream_quality,
                s.is_recording,
                s.audio_muted,
                s.privacy_mode,
                s.whiteboard_active,
                s.keyboard_layout,
                s.active_monitor,
                s.unread_chat_count,
                s.show_chat_panel,
                s.show_file_transfer_modal,
                s.remote_entries.is_empty(),
                s.remote_dir.clone(),
            )
        }) else {
            self.active_tab = ActiveTab::Home;
            return;
        };

        let (
            role,
            permissions,
            transport_kind,
            input_enabled,
            scale_mode,
            _stream_quality,
            is_recording,
            _audio_muted,
            privacy_mode,
            _whiteboard_active,
            _keyboard_layout,
            _active_monitor,
            unread_chat_count,
            _show_chat_panel,
            _show_file_transfer_modal,
            _remote_empty,
            _remote_dir,
        ) = sess_snapshot;

        let mut next_toolbar_menu = self.active_toolbar_menu;

        let fps_val = self
            .sessions
            .get(&peer_id)
            .map(|s| s.current_fps)
            .unwrap_or(0);

        mark_ui_stage(41);
        let toolbar_bg = if self.storage.dark_mode {
            egui::Color32::from_rgb(30, 32, 38)
        } else {
            egui::Color32::from_rgb(244, 245, 248)
        };
        egui::Frame::none()
            .fill(toolbar_bg)
            .inner_margin(egui::Margin::symmetric(8.0, 5.0))
            .rounding(egui::Rounding::same(6.0))
            .show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
            let lang = self.storage.language.clone();
            let disc_btn = egui::Button::new(
                egui::RichText::new(l(&lang, "disconnect")).color(egui::Color32::WHITE),
            )
            .fill(ANYDESK_RED)
            .rounding(egui::Rounding::same(6.0))
            .min_size(egui::vec2(0.0, 26.0));
            if ui.add(disc_btn).clicked() {
                tracing::info!("CLICK: قطع الاتصال");
                let _ = self.cmd_tx.send(UiCommand::SendControl {
                    peer_id: peer_id.clone(),
                    msg: P2pControlMessage::Input(InputEvent::ReleaseAllKeys),
                });
                let _ = self.cmd_tx.send(UiCommand::DisconnectSession(peer_id.clone()));
                tracing::info!("DONE: قطع الاتصال");
            }

            ui.separator();
            let role_text = match role {
                SessionRole::Host => ar("مضيف"),
                SessionRole::Viewer => ar("متحكم"),
            };
            ui.strong(format!("{role_text} - {}", peer_id.formatted()));
            let (t_color, t_label) = match transport_kind {
                TransportKind::P2pDirect => (STATUS_GREEN, "P2P"),
                TransportKind::Relay => (STATUS_YELLOW, "TURN"),
                TransportKind::Connecting => (STATUS_YELLOW, "WebRTC..."),
                TransportKind::Failed => (STATUS_RED, "Failed"),
            };
            let route_badge = self
                .sessions
                .get(&peer_id)
                .and_then(|s| s.route_kind)
                .map(|r| r.badge())
                .unwrap_or("");
            let badge_text = if route_badge.is_empty() {
                t_label.to_string()
            } else {
                format!("{route_badge} {t_label}")
            };
            let (hud_expanded, ping_opt, tx_cnt) = self
                .sessions
                .get(&peer_id)
                .map(|s| (s.show_hud_details, s.ping_ms, s.tx_input_count))
                .unwrap_or((false, None, 0));
            let secs = self
                .sessions
                .get(&peer_id)
                .map(|s| s.started_at.elapsed().as_secs())
                .unwrap_or(0);
            let ping_txt = ping_opt
                .map(|p| format!(" | {p} ms"))
                .unwrap_or_default();
            let hud_arrow = if hud_expanded { "▴" } else { "▾" };
            let hud_label = if role == SessionRole::Viewer && fps_val > 0 {
                format!("● {badge_text} | {fps_val} FPS{ping_txt} | ⏱ {:02}:{:02} {hud_arrow}", secs / 60, secs % 60)
            } else {
                format!("● {badge_text}{ping_txt} | ⏱ {:02}:{:02} {hud_arrow}", secs / 60, secs % 60)
            };
            if ui
                .add(
                    egui::Button::new(egui::RichText::new(hud_label).color(t_color).size(12.0))
                        .rounding(egui::Rounding::same(6.0)),
                )
                .on_hover_text(ar("شارة جودة الاتصال الحية — انقر لعرض/إخفاء التفاصيل"))
                .clicked()
            {
                if let Some(s) = self.sessions.get_mut(&peer_id) {
                    s.show_hud_details = !s.show_hud_details;
                }
            }
            if hud_expanded {
                if role == SessionRole::Viewer {
                    ui.small(format!("TX:{tx_cnt}"));
                } else {
                    let rx_cnt = crate::input_inject::HOST_RX_COUNT
                        .load(std::sync::atomic::Ordering::Relaxed);
                    let inj_cnt = crate::input_inject::HOST_INJ_COUNT
                        .load(std::sync::atomic::Ordering::Relaxed);
                    ui.small(format!("RX:{rx_cnt} INJ:{inj_cnt}"));
                }
            }
            ui.separator();

            if role == SessionRole::Viewer {
                let toggle_menu = |ui: &mut egui::Ui,
                                   next_menu: &mut Option<ToolbarMenu>,
                                   menu: ToolbarMenu,
                                   label: String| {
                    let active = *next_menu == Some(menu);
                    let btn = egui::Button::new(if active {
                        egui::RichText::new(label).color(ANYDESK_RED).strong()
                    } else {
                        egui::RichText::new(label)
                    })
                    .fill(if active {
                        egui::Color32::from_rgba_unmultiplied(239, 68, 59, 36)
                    } else {
                        ui.visuals().widgets.inactive.bg_fill
                    })
                    .rounding(egui::Rounding::same(6.0))
                    .min_size(egui::vec2(0.0, 26.0));
                    if ui.add(btn).clicked() {
                        *next_menu = if active { None } else { Some(menu) };
                    }
                };

                // 4 Organized Category Tabs
                toggle_menu(ui, &mut next_toolbar_menu, ToolbarMenu::Display, format!("🖥 {}", l(&lang, "tab_display")));
                toggle_menu(ui, &mut next_toolbar_menu, ToolbarMenu::Control, format!("🎮 {}", l(&lang, "tab_control")));
                toggle_menu(ui, &mut next_toolbar_menu, ToolbarMenu::Tools, format!("🧰 {}", l(&lang, "tab_tools")));
                toggle_menu(ui, &mut next_toolbar_menu, ToolbarMenu::Permissions, format!("🛡 {}", l(&lang, "tab_permissions")));

                ui.separator();

                // TailRemote-style quick streaming mode pill (Data Saver / Balanced / Maxxing)
                let cur_q = self
                    .sessions
                    .get(&peer_id)
                    .map(|s| s.stream_quality)
                    .unwrap_or(StreamQuality::Balanced);
                let (q_lbl, q_col, next_q) = match cur_q {
                    StreamQuality::Fast => ("Data Saver", STATUS_YELLOW, StreamQuality::Balanced),
                    StreamQuality::Balanced => ("Balanced", STATUS_GREEN, StreamQuality::HighQuality),
                    StreamQuality::HighQuality => ("Maxxing", ANYDESK_RED, StreamQuality::Fast),
                };
                if ui
                    .add(
                        egui::Button::new(egui::RichText::new(format!("⚡ {q_lbl}")).color(q_col).size(12.0))
                            .rounding(egui::Rounding::same(6.0))
                            .min_size(egui::vec2(0.0, 26.0)),
                    )
                    .on_hover_text(ar("تبديل وضع البث السريع: Maxxing / Balanced / Data Saver"))
                    .clicked()
                {
                    if let Some(s) = self.sessions.get_mut(&peer_id) {
                        s.stream_quality = next_q;
                    }
                    let _ = self.cmd_tx.send(UiCommand::SendControl {
                        peer_id: peer_id.clone(),
                        msg: P2pControlMessage::SetQuality { quality: next_q },
                    });
                }

                // Quick-access live session pills
                if permissions.allow_audio {
                    let audio_lbl = if _audio_muted { "🔇" } else { "🔊" };
                    let audio_tip = if _audio_muted {
                        "تشغيل صوت الجهاز البعيد"
                    } else {
                        "كتم صوت الجهاز البعيد"
                    };
                    if ui
                        .add(
                            egui::Button::new(audio_lbl)
                                .rounding(egui::Rounding::same(6.0))
                                .min_size(egui::vec2(30.0, 26.0)),
                        )
                        .on_hover_text(ar(audio_tip))
                        .clicked()
                    {
                        let next_muted = !_audio_muted;
                        if let Some(s) = self.sessions.get_mut(&peer_id) {
                            s.audio_muted = next_muted;
                        }
                        let _ = self.cmd_tx.send(UiCommand::SendControl {
                            peer_id: peer_id.clone(),
                            msg: P2pControlMessage::SetAudioMuted { muted: next_muted },
                        });
                    }
                }

                let rec_btn = egui::Button::new(if is_recording {
                    egui::RichText::new(ar("● إيقاف التسجيل")).color(ANYDESK_RED)
                } else {
                    egui::RichText::new(ar("● تسجيل"))
                })
                .rounding(egui::Rounding::same(6.0))
                .min_size(egui::vec2(0.0, 26.0));
                if ui.add(rec_btn).clicked() {
                    next_toolbar_menu = None;
                    let next_rec = !is_recording;
                    if let Some(s) = self.sessions.get_mut(&peer_id) {
                        s.is_recording = next_rec;
                    }
                    let _ = self.cmd_tx.send(UiCommand::ToggleRecording {
                        peer_id: peer_id.clone(),
                        enable: next_rec,
                    });
                }

                if permissions.allow_input && permissions.allow_system_control {
                    let priv_btn = egui::Button::new(if privacy_mode {
                        egui::RichText::new(ar("👁 شاشة معتمة")).color(ANYDESK_RED)
                    } else {
                        egui::RichText::new(ar("👁 تعتيم الشاشة"))
                    })
                    .rounding(egui::Rounding::same(6.0))
                    .min_size(egui::vec2(0.0, 26.0));
                    if ui
                        .add(priv_btn)
                        .on_hover_text(ar("تعتيم شاشة الجهاز المضيف أثناء الجلسة"))
                        .clicked()
                    {
                        let next_priv = !privacy_mode;
                        if let Some(s) = self.sessions.get_mut(&peer_id) {
                            s.privacy_mode = next_priv;
                        }
                        let _ = self.cmd_tx.send(UiCommand::SendControl {
                            peer_id: peer_id.clone(),
                            msg: P2pControlMessage::SetPrivacyMode { enabled: next_priv },
                        });
                    }
                }

                let wb_active = self
                    .sessions
                    .get(&peer_id)
                    .map(|s| s.whiteboard_active)
                    .unwrap_or(false);
                if ui
                    .add(
                        egui::Button::new(if wb_active {
                            egui::RichText::new(ar("✏ إيقاف الشرح")).color(ANYDESK_RED)
                        } else {
                            egui::RichText::new(ar("✏ قلم الشرح"))
                        })
                        .rounding(egui::Rounding::same(6.0))
                        .min_size(egui::vec2(0.0, 26.0)),
                    )
                    .clicked()
                {
                    if let Some(s) = self.sessions.get_mut(&peer_id) {
                        s.whiteboard_active = !s.whiteboard_active;
                    }
                }

                let live_bar_on = self
                    .sessions
                    .get(&peer_id)
                    .map(|s| s.show_live_sys_bar)
                    .unwrap_or(false);
                if ui
                    .add(
                        egui::Button::new(if live_bar_on {
                            egui::RichText::new(ar("📈 الموارد")).color(ANYDESK_RED)
                        } else {
                            egui::RichText::new(ar("📈 الموارد"))
                        })
                        .rounding(egui::Rounding::same(6.0))
                        .min_size(egui::vec2(0.0, 26.0)),
                    )
                    .on_hover_text(ar("إظهار/إخفاء شريط مراقبة موارد الجهاز المضيف"))
                    .clicked()
                {
                    if let Some(s) = self.sessions.get_mut(&peer_id) {
                        s.show_live_sys_bar = !s.show_live_sys_bar;
                    }
                }

                let sys_open = self
                    .sessions
                    .get(&peer_id)
                    .map(|s| s.show_system_monitor)
                    .unwrap_or(false);
                if ui
                    .add(
                        egui::Button::new(ar("📊 النظام"))
                            .fill(if sys_open {
                                egui::Color32::from_rgba_unmultiplied(239, 68, 59, 36)
                            } else {
                                ui.visuals().widgets.inactive.bg_fill
                            })
                            .rounding(egui::Rounding::same(6.0))
                            .min_size(egui::vec2(0.0, 26.0)),
                    )
                    .on_hover_text(ar("بيانات المعالج والذاكرة والتطبيقات المشغلة"))
                    .clicked()
                {
                    next_toolbar_menu = None;
                    let opening = !sys_open;
                    if let Some(s) = self.sessions.get_mut(&peer_id) {
                        s.show_system_monitor = opening;
                    }
                    if opening {
                        let _ = self.cmd_tx.send(UiCommand::SendControl {
                            peer_id: peer_id.clone(),
                            msg: P2pControlMessage::GetSystemStatsRequest,
                        });
                    }
                }
            }

            let chat_label = if unread_chat_count > 0 {
                ar(&format!("💬 الدردشة ({unread_chat_count})"))
            } else {
                ar("💬 الدردشة")
            };
            if ui
                .add(
                    egui::Button::new(chat_label)
                        .rounding(egui::Rounding::same(6.0))
                        .min_size(egui::vec2(0.0, 26.0)),
                )
                .clicked()
            {
                if let Some(s) = self.sessions.get_mut(&peer_id) {
                    s.show_chat_panel = !s.show_chat_panel;
                    if s.show_chat_panel {
                        s.unread_chat_count = 0;
                    }
                }
            }
        });
        });

        // Background 2-second poll for Ping RTT & live host system monitor bar
        if role == SessionRole::Viewer {
            let (should_poll_ping, should_poll_stats) = self
                .sessions
                .get(&peer_id)
                .map(|s| {
                    let due = s.last_stats_poll_at.elapsed() >= Duration::from_secs(2);
                    (due, due && s.show_live_sys_bar)
                })
                .unwrap_or((false, false));
            if should_poll_ping {
                if let Some(s) = self.sessions.get_mut(&peer_id) {
                    s.last_stats_poll_at = Instant::now();
                }
                let ts_ms = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                let _ = self.cmd_tx.send(UiCommand::SendControl {
                    peer_id: peer_id.clone(),
                    msg: P2pControlMessage::Ping { ts_ms },
                });
                if should_poll_stats {
                    let _ = self.cmd_tx.send(UiCommand::SendControl {
                        peer_id: peer_id.clone(),
                        msg: P2pControlMessage::GetSystemStatsRequest,
                    });
                }
            }

            if let Some((wb_on, wb_tool, wb_col, live_on, stats_opt)) =
                self.sessions.get(&peer_id).map(|s| {
                    (
                        s.whiteboard_active,
                        s.whiteboard_tool,
                        s.whiteboard_color,
                        s.show_live_sys_bar,
                        s.remote_system_stats.clone(),
                    )
                })
            {
                if live_on {
                    if let Some(st) = stats_opt {
                        let ram_pct = if st.ram_total_mb == 0 {
                            0.0
                        } else {
                            (st.ram_used_mb as f32 / st.ram_total_mb as f32) * 100.0
                        };
                        let disk_txt = st
                            .disk_c_free_gb
                            .map(|g| format!("  |  C:\\ Free: {g:.1} GB"))
                            .unwrap_or_default();
                        ui.horizontal(|ui| {
                            ui.small(ar(&format!(
                                "📈 موارد المضيف: CPU {:.1}%  |  RAM {:.0}% ({}/{} MB){disk_txt}",
                                st.cpu_usage_percent, ram_pct, st.ram_used_mb, st.ram_total_mb
                            )));
                        });
                    }
                }
                if wb_on {
                    ui.horizontal(|ui| {
                        ui.small(t(&self.storage.language, "أداة الشرح:", "Tool:"));
                        for (tool, key) in [
                            (WhiteboardTool::Freehand, "freehand"),
                            (WhiteboardTool::Arrow, "arrow"),
                            (WhiteboardTool::Rect, "rectangle"),
                            (WhiteboardTool::Laser, "laser_pointer"),
                        ] {
                            if ui.selectable_label(wb_tool == tool, l(&self.storage.language, key)).clicked() {
                                if let Some(s) = self.sessions.get_mut(&peer_id) {
                                    s.whiteboard_tool = tool;
                                }
                            }
                        }
                        ui.separator();
                        for (rgb, name) in [
                            ([239, 68, 59], "أحمر"),
                            ([34, 197, 94], "أخضر"),
                            ([59, 130, 246], "أزرق"),
                            ([250, 204, 21], "أصفر"),
                        ] {
                            let c = egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                            let btn = egui::Button::new(
                                egui::RichText::new("●").color(c).size(15.0),
                            )
                            .selected(wb_col == rgb);
                            if ui.add(btn).on_hover_text(ar(name)).clicked() {
                                if let Some(s) = self.sessions.get_mut(&peer_id) {
                                    s.whiteboard_color = rgb;
                                }
                            }
                        }
                        if ui.small_button(ar("مسح الكل")).clicked() {
                            if let Some(s) = self.sessions.get_mut(&peer_id) {
                                s.whiteboard_strokes.clear();
                            }
                            let _ = self.cmd_tx.send(UiCommand::SendControl {
                                peer_id: peer_id.clone(),
                                msg: P2pControlMessage::WhiteboardClear,
                            });
                        }
                    });
                }
            }
        }

        self.active_toolbar_menu = next_toolbar_menu;

        ui.separator();

        if role == SessionRole::Host {
            if privacy_mode {
                let esc_pressed = ctx.input(|i| i.key_pressed(egui::Key::Escape));
                egui::Frame::none()
                    .fill(egui::Color32::BLACK)
                    .show(ui, |ui| {
                        ui.centered_and_justified(|ui| {
                            ui.vertical_centered(|ui| {
                                ui.colored_label(
                                    egui::Color32::WHITE,
                                    ar("وضع الخصوصية مفعّل — الشاشة محجوبة مؤقتاً"),
                                );
                                ui.add_space(10.0);
                                if ui.button(ar("إلغاء حجب الشاشة")).clicked() || esc_pressed {
                                    if let Some(s) = self.sessions.get_mut(&peer_id) {
                                        s.privacy_mode = false;
                                    }
                                }
                            });
                        });
                    });
            } else {
                ui.centered_and_justified(|ui| {
                    ui.label(ar("جلسة مشاركة الشاشة نشطة حالياً. يمكنك استخدام الدردشة أو قطع الاتصال في أي وقت."));
                });
            }
            return;
        }

        let Some(tex) = self
            .sessions
            .get(&peer_id)
            .and_then(|s| s.remote_texture.clone())
        else {
            ui.centered_and_justified(|ui| {
                ui.label(ar("بانتظار وصول أول إطار من الشاشة البعيدة..."));
            });
            return;
        };

        let tex_size = tex.size_vec2();
        let allow_input = permissions.allow_input && input_enabled;
        mark_ui_stage(42);

        match scale_mode {
            ScaleMode::Fit => {
                let avail = ui.available_size();
                let scale = (avail.x / tex_size.x).min(avail.y / tex_size.y).max(0.01);
                let draw_size = tex_size * scale;
                ui.vertical_centered(|ui| {
                    ui.add_space(((avail.y - draw_size.y) * 0.5).max(0.0));
                    self.render_viewer_canvas(ui, ctx, &peer_id, &tex, draw_size, allow_input);
                });
            }
            ScaleMode::Stretch => {
                let avail = ui.available_size();
                self.render_viewer_canvas(ui, ctx, &peer_id, &tex, avail.max(egui::vec2(10.0, 10.0)), allow_input);
            }
            ScaleMode::Original => {
                egui::ScrollArea::both().show(ui, |ui| {
                    self.render_viewer_canvas(ui, ctx, &peer_id, &tex, tex_size, allow_input);
                });
            }
        }
    }

    fn render_viewer_canvas(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        peer_id: &DeviceId,
        tex: &egui::TextureHandle,
        draw_size: egui::Vec2,
        allow_input: bool,
    ) {
        mark_ui_stage(43);
        let (rect, response) = ui.allocate_exact_size(
            draw_size,
            egui::Sense::click_and_drag().union(egui::Sense::focusable_noninteractive()),
        );
        if allow_input
            && self.active_toolbar_menu.is_none()
            && !ctx.memory(|m| m.any_popup_open())
            && (response.clicked()
                || response.clicked_by(egui::PointerButton::Secondary)
                || response.drag_started()
                || (response.hovered() && ctx.input(|i| i.pointer.any_pressed())))
        {
            response.request_focus();
        }
        mark_ui_stage(44);
        ui.painter().image(
            tex.id(),
            rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );

        let (whiteboard_active, whiteboard_tool) = self
            .sessions
            .get(peer_id)
            .map(|s| (s.whiteboard_active, s.whiteboard_tool))
            .unwrap_or((false, WhiteboardTool::Freehand));

        if let Some(sess) = self.sessions.get_mut(peer_id) {
            // Paint fading laser pointer if active
            if let Some((lx, ly, at)) = sess.laser_pos {
                let elapsed = at.elapsed().as_secs_f32();
                if elapsed < 1.2 {
                    let alpha = ((1.0 - (elapsed / 1.2)) * 220.0).clamp(0.0, 255.0) as u8;
                    let lpos = egui::pos2(
                        rect.min.x + lx * rect.width(),
                        rect.min.y + ly * rect.height(),
                    );
                    ui.painter().circle_filled(
                        lpos,
                        11.0,
                        egui::Color32::from_rgba_unmultiplied(239, 68, 59, alpha / 3),
                    );
                    ui.painter().circle_filled(
                        lpos,
                        5.5,
                        egui::Color32::from_rgba_unmultiplied(255, 60, 50, alpha),
                    );
                    ctx.request_repaint_after(Duration::from_millis(33));
                } else {
                    sess.laser_pos = None;
                }
            }
            // Paint existing whiteboard strokes
            for stroke in &sess.whiteboard_strokes {
                let pts: Vec<egui::Pos2> = stroke
                    .points
                    .iter()
                    .map(|(nx, ny)| {
                        egui::pos2(
                            rect.min.x + nx * rect.width(),
                            rect.min.y + ny * rect.height(),
                        )
                    })
                    .collect();
                if pts.len() >= 2 {
                    let col = egui::Color32::from_rgb(
                        stroke.color[0],
                        stroke.color[1],
                        stroke.color[2],
                    );
                    ui.painter().add(egui::Shape::line(
                        pts,
                        egui::Stroke::new(3.0_f32, col),
                    ));
                }
            }

            if whiteboard_active {
                let tool = sess.whiteboard_tool;
                let wb_col = sess.whiteboard_color;
                let wb_c32 = egui::Color32::from_rgb(wb_col[0], wb_col[1], wb_col[2]);
                if tool == WhiteboardTool::Laser {
                    if response.hovered() || response.dragged() {
                        if let Some(pos) = response.hover_pos().or_else(|| response.interact_pointer_pos()) {
                            let nx = ((pos.x - rect.min.x) / rect.width()).clamp(0.0, 1.0);
                            let ny = ((pos.y - rect.min.y) / rect.height()).clamp(0.0, 1.0);
                            sess.laser_pos = Some((nx, ny, Instant::now()));
                        }
                    }
                } else {
                    if response.dragged() {
                        if let Some(pos) = response.interact_pointer_pos() {
                            let nx = ((pos.x - rect.min.x) / rect.width()).clamp(0.0, 1.0);
                            let ny = ((pos.y - rect.min.y) / rect.height()).clamp(0.0, 1.0);
                            let buf = sess.active_stroke.get_or_insert_with(Vec::new);
                            match tool {
                                WhiteboardTool::Freehand => buf.push((nx, ny)),
                                WhiteboardTool::Arrow | WhiteboardTool::Rect => {
                                    if buf.is_empty() {
                                        buf.push((nx, ny));
                                    } else if buf.len() == 1 {
                                        buf.push((nx, ny));
                                    } else {
                                        buf[1] = (nx, ny);
                                    }
                                }
                                WhiteboardTool::Laser => {}
                            }
                        }
                    }
                    if let Some(active) = &sess.active_stroke {
                        let shape_pts = build_annotation_points(tool, active);
                        let pts: Vec<egui::Pos2> = shape_pts
                            .iter()
                            .map(|(nx, ny)| {
                                egui::pos2(
                                    rect.min.x + nx * rect.width(),
                                    rect.min.y + ny * rect.height(),
                                )
                            })
                            .collect();
                        if pts.len() >= 2 {
                            ui.painter().add(egui::Shape::line(
                                pts,
                                egui::Stroke::new(3.0_f32, wb_c32),
                            ));
                        }
                    }
                    if response.drag_stopped() {
                        if let Some(raw_pts) = sess.active_stroke.take() {
                            let points = build_annotation_points(tool, &raw_pts);
                            if points.len() >= 2 {
                                sess.whiteboard_strokes.push(WhiteboardStroke {
                                    points: points.clone(),
                                    color: wb_col,
                                });
                                let _ = self.cmd_tx.send(UiCommand::SendControl {
                                    peer_id: peer_id.clone(),
                                    msg: P2pControlMessage::WhiteboardStroke {
                                        points,
                                        color: wb_col,
                                    },
                                });
                            }
                        }
                    }
                }
            }
            if self.storage.show_remote_cursor {
                if let Some((nx, ny)) = sess.last_pointer_norm {
                    let cpos = egui::pos2(
                        rect.min.x + (nx as f32) * rect.width(),
                        rect.min.y + (ny as f32) * rect.height(),
                    );
                    ui.painter()
                        .circle_filled(cpos, 4.5, egui::Color32::WHITE);
                    ui.painter().circle_stroke(
                        cpos,
                        4.5,
                        egui::Stroke::new(1.5_f32, ANYDESK_RED),
                    );
                }
            }
        }

        let modal_blocking_input = self.sessions.get(peer_id).map(|s| {
            s.show_file_transfer_modal
                || s.show_clipboard_modal
                || s.show_chat_panel
                || s.show_system_monitor
        }).unwrap_or(false);
        // 3-Zone File Drop (Downloads / Desktop / Clipboard)
        let (hovered_files, dropped_files, pointer_pos) = ctx.input(|i| {
            (
                !i.raw.hovered_files.is_empty(),
                i.raw.dropped_files.clone(),
                i.pointer.hover_pos().or_else(|| i.pointer.interact_pos()),
            )
        });
        if hovered_files {
            let zone_h = 64.0;
            let bar_rect = egui::Rect::from_min_max(
                egui::pos2(rect.min.x + 12.0, (rect.max.y - zone_h - 12.0).max(rect.min.y)),
                egui::pos2(rect.max.x - 12.0, rect.max.y - 12.0),
            );
            let w3 = bar_rect.width() / 3.0;
            let zones = [
                ("📥 التنزيلات (Downloads)", egui::Color32::from_rgba_unmultiplied(30, 58, 138, 220)),
                ("🖥 سطح المكتب (Desktop)", egui::Color32::from_rgba_unmultiplied(20, 83, 45, 220)),
                ("📋 الحافظة (Clipboard)", egui::Color32::from_rgba_unmultiplied(153, 27, 27, 220)),
            ];
            for (idx, (label, bg)) in zones.iter().enumerate() {
                let zr = egui::Rect::from_min_max(
                    egui::pos2(bar_rect.min.x + w3 * idx as f32 + 4.0, bar_rect.min.y),
                    egui::pos2(bar_rect.min.x + w3 * (idx + 1) as f32 - 4.0, bar_rect.max.y),
                );
                let is_over = pointer_pos.is_some_and(|p| zr.contains(p));
                ui.painter().rect_filled(zr, 8.0, *bg);
                if is_over {
                    ui.painter().rect_stroke(zr, 8.0, egui::Stroke::new(2.0_f32, egui::Color32::WHITE));
                }
                ui.painter().text(
                    zr.center(),
                    egui::Align2::CENTER_CENTER,
                    ar(label),
                    egui::FontId::proportional(13.0),
                    egui::Color32::WHITE,
                );
            }
        }
        if !dropped_files.is_empty() {
            let zone_idx = pointer_pos
                .map(|p| {
                    let rel = ((p.x - rect.min.x) / rect.width().max(1.0)).clamp(0.0, 0.999);
                    (rel * 3.0) as usize
                })
                .unwrap_or(0);
            for df in dropped_files {
                if let Some(path) = df.path {
                    if zone_idx == 2 {
                        let text = std::fs::read(&path)
                            .ok()
                            .filter(|b| b.len() <= 256 * 1024)
                            .and_then(|b| String::from_utf8(b).ok())
                            .unwrap_or_else(|| path.to_string_lossy().to_string());
                        let _ = self.cmd_tx.send(UiCommand::SendClipboard {
                            to: peer_id.clone(),
                            text,
                        });
                        self.status_banner = Some("تم إرسال محتوى الملف إلى حافظة المضيف".into());
                    } else {
                        let _ = self.cmd_tx.send(UiCommand::UploadFile {
                            peer_id: peer_id.clone(),
                            local_path: path.clone(),
                        });
                        let zone_name = if zone_idx == 1 { "Desktop" } else { "Downloads" };
                        self.status_banner = Some(format!("جاري إرسال الملف ({zone_name})..."));
                    }
                }
            }
        }

        // Multi-Monitor Side-by-Side / Picture-in-Picture quick switcher overlay
        let mon_mode = self
            .sessions
            .get(&peer_id)
            .map(|s| (s.monitor_view_mode, s.active_monitor))
            .unwrap_or((MonitorViewMode::Single, 1));
        if mon_mode.0 != MonitorViewMode::Single {
            let pip_w = if mon_mode.0 == MonitorViewMode::SideBySide { 220.0 } else { 170.0 };
            let pip_rect = egui::Rect::from_min_size(
                egui::pos2((rect.max.x - pip_w - 14.0).max(rect.min.x), (rect.max.y - 94.0).max(rect.min.y)),
                egui::vec2(pip_w, 80.0),
            );
            ui.painter().rect_filled(
                pip_rect,
                8.0,
                egui::Color32::from_rgba_unmultiplied(18, 20, 26, 225),
            );
            ui.painter().rect_stroke(
                pip_rect,
                8.0,
                egui::Stroke::new(1.5_f32, ANYDESK_RED),
            );
            let next_mon = if mon_mode.1 >= 4 { 1 } else { mon_mode.1 + 1 };
            let mode_lbl = if mon_mode.0 == MonitorViewMode::SideBySide {
                format!("🖥 شاشة [{0}] | [{next_mon}] (انقر للتبديل)", mon_mode.1)
            } else {
                format!("PiP: شاشة [{next_mon}]")
            };
            ui.painter().text(
                pip_rect.center(),
                egui::Align2::CENTER_CENTER,
                ar(&mode_lbl),
                egui::FontId::proportional(12.0),
                egui::Color32::WHITE,
            );
            let pip_resp = ui.interact(pip_rect, ui.id().with(("pip_mon", peer_id)), egui::Sense::click());
            if pip_resp.clicked() {
                if let Some(s) = self.sessions.get_mut(&peer_id) {
                    s.active_monitor = next_mon;
                }
                let _ = self.cmd_tx.send(UiCommand::SendControl {
                    peer_id: peer_id.clone(),
                    msg: P2pControlMessage::SwitchMonitor,
                });
            }
        }

        let whiteboard_blocking = whiteboard_active && whiteboard_tool != WhiteboardTool::Laser;
        if allow_input
            && !whiteboard_blocking
            && self.active_toolbar_menu.is_none()
            && !modal_blocking_input
        {
            mark_ui_stage(45);
            self.forward_viewer_input(ctx, peer_id, rect, &response);
            mark_ui_stage(48);
        }
    }

    fn forward_viewer_input(
        &mut self,
        ctx: &egui::Context,
        peer_id: &DeviceId,
        rect: egui::Rect,
        response: &egui::Response,
    ) {
        let to_norm = |pos: egui::Pos2| -> (f64, f64) {
            let nx = ((pos.x - rect.min.x) / rect.width().max(1.0)).clamp(0.0, 1.0) as f64;
            let ny = ((pos.y - rect.min.y) / rect.height().max(1.0)).clamp(0.0, 1.0) as f64;
            (nx, ny)
        };

        let pointer_pos = response
            .hover_pos()
            .or_else(|| response.interact_pointer_pos());
        if let Some(pos) = pointer_pos {
            let norm = to_norm(pos);
            if let Some(sess) = self.sessions.get_mut(peer_id) {
                let moved_enough = match sess.last_pointer_norm {
                    Some((px, py)) => {
                        ((px - norm.0).abs() >= 0.0015 || (py - norm.1).abs() >= 0.0015)
                            && sess.last_mouse_move_at.elapsed() >= Duration::from_millis(12)
                    }
                    None => true,
                };
                if moved_enough {
                    sess.last_pointer_norm = Some(norm);
                    sess.last_mouse_move_at = Instant::now();
                    sess.tx_input_count = sess.tx_input_count.saturating_add(1);
                    let _ = self.cmd_tx.send(UiCommand::SendControl {
                        peer_id: peer_id.clone(),
                        msg: P2pControlMessage::Input(InputEvent::MouseMove {
                            x: norm.0,
                            y: norm.1,
                        }),
                    });
                }
            }
        }

        mark_ui_stage(46);
        let other_widget_focused = ctx.memory(|m| m.focused().is_some_and(|id| id != response.id));
        let has_focus = response.has_focus();
        let is_hovered = response.hovered();
        let allow_clipboard = self
            .sessions
            .get(peer_id)
            .map(|s| s.permissions.allow_clipboard)
            .unwrap_or(false);
        let mut sent_input_events: u64 = 0;
        ctx.input(|input| {
            let modifiers = Modifiers {
                ctrl: input.modifiers.ctrl,
                alt: input.modifiers.alt,
                shift: input.modifiers.shift,
                meta: input.modifiers.mac_cmd || input.modifiers.command,
            };

            for ev in &input.events {
                match ev {
                    egui::Event::PointerButton {
                        pos,
                        button,
                        pressed,
                        ..
                    } if rect.contains(*pos) || (!*pressed && has_focus) => {
                        let (x, y) = to_norm(*pos);
                        let btn = match button {
                            egui::PointerButton::Primary => MouseButton::Left,
                            egui::PointerButton::Secondary => MouseButton::Right,
                            egui::PointerButton::Middle => MouseButton::Middle,
                            _ => continue,
                        };
                        let msg = if *pressed {
                            InputEvent::MouseDown { x, y, button: btn }
                        } else {
                            InputEvent::MouseUp { x, y, button: btn }
                        };
                        tracing::debug!(?msg, "Viewer sending mouse button");
                        sent_input_events += 1;
                        let _ = self.cmd_tx.send(UiCommand::SendControl {
                            peer_id: peer_id.clone(),
                            msg: P2pControlMessage::Input(msg),
                        });
                    }
                    egui::Event::MouseWheel { delta, .. } if is_hovered => {
                        sent_input_events += 1;
                        let _ = self.cmd_tx.send(UiCommand::SendControl {
                            peer_id: peer_id.clone(),
                            msg: P2pControlMessage::Input(InputEvent::MouseWheel {
                                delta_x: delta.x as f64,
                                delta_y: delta.y as f64,
                            }),
                        });
                    }
                    egui::Event::Copy if !other_widget_focused => {
                        let ctrl_mods = Modifiers {
                            ctrl: true,
                            alt: false,
                            shift: false,
                            meta: false,
                        };
                        tracing::info!("Viewer forwarding Ctrl+C (Event::Copy)");
                        sent_input_events += 2;
                        let _ = self.cmd_tx.send(UiCommand::SendControl {
                            peer_id: peer_id.clone(),
                            msg: P2pControlMessage::Input(InputEvent::KeyDown {
                                key: "c".into(),
                                modifiers: ctrl_mods,
                            }),
                        });
                        let _ = self.cmd_tx.send(UiCommand::SendControl {
                            peer_id: peer_id.clone(),
                            msg: P2pControlMessage::Input(InputEvent::KeyUp {
                                key: "c".into(),
                                modifiers: ctrl_mods,
                            }),
                        });
                    }
                    egui::Event::Cut if !other_widget_focused => {
                        let ctrl_mods = Modifiers {
                            ctrl: true,
                            alt: false,
                            shift: false,
                            meta: false,
                        };
                        tracing::info!("Viewer forwarding Ctrl+X (Event::Cut)");
                        sent_input_events += 2;
                        let _ = self.cmd_tx.send(UiCommand::SendControl {
                            peer_id: peer_id.clone(),
                            msg: P2pControlMessage::Input(InputEvent::KeyDown {
                                key: "x".into(),
                                modifiers: ctrl_mods,
                            }),
                        });
                        let _ = self.cmd_tx.send(UiCommand::SendControl {
                            peer_id: peer_id.clone(),
                            msg: P2pControlMessage::Input(InputEvent::KeyUp {
                                key: "x".into(),
                                modifiers: ctrl_mods,
                            }),
                        });
                    }
                    egui::Event::Paste(text) if !other_widget_focused => {
                        if allow_clipboard && !text.is_empty() {
                            let _ = self.cmd_tx.send(UiCommand::SendClipboard {
                                to: peer_id.clone(),
                                text: text.clone(),
                            });
                        }
                        let ctrl_mods = Modifiers {
                            ctrl: true,
                            alt: false,
                            shift: false,
                            meta: false,
                        };
                        tracing::info!("Viewer forwarding Ctrl+V (Event::Paste)");
                        sent_input_events += 2;
                        let _ = self.cmd_tx.send(UiCommand::SendControl {
                            peer_id: peer_id.clone(),
                            msg: P2pControlMessage::Input(InputEvent::KeyDown {
                                key: "v".into(),
                                modifiers: ctrl_mods,
                            }),
                        });
                        let _ = self.cmd_tx.send(UiCommand::SendControl {
                            peer_id: peer_id.clone(),
                            msg: P2pControlMessage::Input(InputEvent::KeyUp {
                                key: "v".into(),
                                modifiers: ctrl_mods,
                            }),
                        });
                    }
                    egui::Event::Key {
                        key,
                        pressed,
                        repeat,
                        ..
                    } if !repeat && !other_widget_focused => {
                        if let Some(name) = egui_key_name(*key) {
                            tracing::info!(?key, pressed, %name, "Viewer queuing keyboard event");
                            let msg = if *pressed {
                                InputEvent::KeyDown {
                                    key: name,
                                    modifiers,
                                }
                            } else {
                                InputEvent::KeyUp {
                                    key: name,
                                    modifiers,
                                }
                            };
                            sent_input_events += 1;
                            let _ = self.cmd_tx.send(UiCommand::SendControl {
                                peer_id: peer_id.clone(),
                                msg: P2pControlMessage::Input(msg),
                            });
                        }
                    }
                    egui::Event::Text(text) if !other_widget_focused => {
                        for ch in text.chars().filter(|c| !c.is_control() && !c.is_ascii()) {
                            let s = ch.to_string();
                            tracing::info!(%s, "Viewer queuing unicode text event");
                            sent_input_events += 2;
                            let _ = self.cmd_tx.send(UiCommand::SendControl {
                                peer_id: peer_id.clone(),
                                msg: P2pControlMessage::Input(InputEvent::KeyDown {
                                    key: s.clone(),
                                    modifiers: Modifiers::default(),
                                }),
                            });
                            let _ = self.cmd_tx.send(UiCommand::SendControl {
                                peer_id: peer_id.clone(),
                                msg: P2pControlMessage::Input(InputEvent::KeyUp {
                                    key: s,
                                    modifiers: Modifiers::default(),
                                }),
                            });
                        }
                    }
                    _ => {}
                }
            }
        });
        if sent_input_events > 0 {
            if let Some(sess) = self.sessions.get_mut(peer_id) {
                sess.tx_input_count = sess.tx_input_count.saturating_add(sent_input_events);
            }
        }
    }

    pub(crate) fn render_toolbar_menu_overlay(&mut self, ctx: &egui::Context) {
        let Some(menu) = self.active_toolbar_menu else {
            return;
        };
        let ActiveTab::Session(peer_id) = self.active_tab.clone() else {
            self.active_toolbar_menu = None;
            return;
        };
        let Some((
            permissions,
            input_enabled,
            scale_mode,
            stream_quality,
            audio_muted,
            privacy_mode,
            whiteboard_active,
            keyboard_layout,
            active_monitor,
        )) = self.sessions.get(&peer_id).map(|s| {
            (
                s.permissions.clone(),
                s.viewer_input_enabled,
                s.scale_mode,
                s.stream_quality,
                s.audio_muted,
                s.privacy_mode,
                s.whiteboard_active,
                s.keyboard_layout,
                s.active_monitor,
            )
        })
        else {
            self.active_toolbar_menu = None;
            return;
        };

        let (bg, border) = if self.storage.dark_mode {
            (
                egui::Color32::from_rgb(36, 39, 46),
                egui::Color32::from_rgb(72, 76, 88),
            )
        } else {
            (
                egui::Color32::from_rgb(255, 255, 255),
                egui::Color32::from_rgb(215, 218, 224),
            )
        };

        let mut close_menu = false;
        let mut take_screenshot = false;

        egui::Area::new(egui::Id::new("session_toolbar_menu"))
            .anchor(egui::Align2::CENTER_TOP, [0.0, 96.0])
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(bg)
                    .stroke(egui::Stroke::new(1.0_f32, border))
                    .rounding(egui::Rounding::same(8.0))
                    .shadow(egui::epaint::Shadow {
                        offset: egui::vec2(0.0, 4.0),
                        blur: 14.0,
                        spread: 0.0,
                        color: egui::Color32::from_black_alpha(60),
                    })
                    .inner_margin(egui::Margin::same(12.0))
                    .show(ui, |ui| {
                        ui.set_min_width(275.0);
                        ui.horizontal(|ui| {
                            if ui.small_button("×").clicked() {
                                close_menu = true;
                            }
                            ui.add_space(6.0);
                            let title = match menu {
                                ToolbarMenu::Display => "🖥 إعدادات العرض والشاشة",
                                ToolbarMenu::Control => "🎮 إعدادات التحكم ولوحة المفاتيح",
                                ToolbarMenu::Tools => "🧰 الأدوات والملفات",
                                ToolbarMenu::Permissions => "🛡 صلاحيات الجلسة",
                            };
                            ui.strong(ar(title));
                        });
                        ui.separator();

                        match menu {
                            ToolbarMenu::Display => {
                                ui.strong(ar("الشاشات"));
                                ui.horizontal(|ui| {
                                    ui.label(ar(&format!("الشاشة الحالية: [{active_monitor}]")));
                                    if ui.button(ar("تبديل الشاشة التالية")).clicked() {
                                        if let Some(s) = self.sessions.get_mut(&peer_id) {
                                            s.active_monitor = if s.active_monitor >= 4 {
                                                1
                                            } else {
                                                s.active_monitor + 1
                                            };
                                        }
                                        let _ = self.cmd_tx.send(UiCommand::SendControl {
                                            peer_id: peer_id.clone(),
                                            msg: P2pControlMessage::SwitchMonitor,
                                        });
                                        close_menu = true;
                                    }
                                });
                                let cur_mon_mode = self
                                    .sessions
                                    .get(&peer_id)
                                    .map(|s| s.monitor_view_mode)
                                    .unwrap_or(MonitorViewMode::Single);
                                ui.horizontal(|ui| {
                                    for (mm, lbl) in [
                                        (MonitorViewMode::Single, "شاشة واحدة"),
                                        (MonitorViewMode::SideBySide, "جنباً إلى جنب"),
                                        (MonitorViewMode::PictureInPicture, "PiP مصغّرة"),
                                    ] {
                                        if ui.radio(cur_mon_mode == mm, ar(lbl)).clicked() {
                                            if let Some(s) = self.sessions.get_mut(&peer_id) {
                                                s.monitor_view_mode = mm;
                                            }
                                        }
                                    }
                                });
                                ui.separator();

                                ui.strong(ar("وضع العرض"));
                                for (mode, lbl) in [
                                    (ScaleMode::Fit, "ملاءمة الشاشة"),
                                    (ScaleMode::Stretch, "ملء الإطار"),
                                    (ScaleMode::Original, "حجم أصلي 1:1"),
                                ] {
                                    if ui.radio(scale_mode == mode, ar(lbl)).clicked() {
                                        if let Some(s) = self.sessions.get_mut(&peer_id) {
                                            s.scale_mode = mode;
                                        }
                                    }
                                }
                                let mut fs = self.fullscreen_session;
                                if ui.checkbox(&mut fs, ar("ملء الشاشة (F11)")).changed() {
                                    self.fullscreen_session = fs;
                                    ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(fs));
                                }
                                ui.separator();

                                ui.strong(ar("جودة البث"));
                                for (q, lbl) in [
                                    (StreamQuality::Fast, "سريع (Fast)"),
                                    (StreamQuality::Balanced, "متوازن (Balanced)"),
                                    (StreamQuality::HighQuality, "دقة عالية (High / Crisp)"),
                                ] {
                                    if ui.radio(stream_quality == q, ar(lbl)).clicked() {
                                        if let Some(s) = self.sessions.get_mut(&peer_id) {
                                            s.stream_quality = q;
                                        }
                                        let _ = self.cmd_tx.send(UiCommand::SendControl {
                                            peer_id: peer_id.clone(),
                                            msg: P2pControlMessage::SetQuality { quality: q },
                                        });
                                    }
                                }
                                ui.separator();

                                if ui
                                    .checkbox(
                                        &mut self.storage.show_remote_cursor,
                                        ar("إظهار مؤشر الماوس البعيد"),
                                    )
                                    .changed()
                                {
                                    self.storage.save();
                                }
                                if permissions.allow_input && permissions.allow_system_control {
                                    let mut priv_m = privacy_mode;
                                    if ui
                                        .checkbox(&mut priv_m, ar("حجب الشاشة البعيدة (الخصوصية)"))
                                        .changed()
                                    {
                                        if let Some(s) = self.sessions.get_mut(&peer_id) {
                                            s.privacy_mode = priv_m;
                                        }
                                        let _ = self.cmd_tx.send(UiCommand::SendControl {
                                            peer_id: peer_id.clone(),
                                            msg: P2pControlMessage::SetPrivacyMode { enabled: priv_m },
                                        });
                                    }
                                }
                                ui.add_space(4.0);
                                if ui.button(ar("📷 أخذ لقطة شاشة")).clicked() {
                                    take_screenshot = true;
                                    close_menu = true;
                                }
                            }
                            ToolbarMenu::Control => {
                                if permissions.allow_input {
                                    let mut enabled_mut = input_enabled;
                                    if ui
                                        .checkbox(
                                            &mut enabled_mut,
                                            ar("السماح بالتحكم بالماوس والكيبورد"),
                                        )
                                        .changed()
                                    {
                                        if let Some(s) = self.sessions.get_mut(&peer_id) {
                                            s.viewer_input_enabled = enabled_mut;
                                        }
                                        if !enabled_mut {
                                            let _ = self.cmd_tx.send(UiCommand::SendControl {
                                                peer_id: peer_id.clone(),
                                                msg: P2pControlMessage::Input(
                                                    InputEvent::ReleaseAllKeys,
                                                ),
                                            });
                                        }
                                    }
                                    if ui.button(ar("إطلاق المفاتيح العالقة")).clicked() {
                                        let _ = self.cmd_tx.send(UiCommand::SendControl {
                                            peer_id: peer_id.clone(),
                                            msg: P2pControlMessage::Input(
                                                InputEvent::ReleaseAllKeys,
                                            ),
                                        });
                                        close_menu = true;
                                    }
                                    ui.separator();

                                    ui.strong(ar("تخطيط لوحة المفاتيح"));
                                    for (mode, lbl) in [
                                        (KeyboardLayoutMode::Translate, "ترجمة (Translate)"),
                                        (KeyboardLayoutMode::Map1to1, "تطابق 1:1 (Map 1:1)"),
                                        (KeyboardLayoutMode::Auto, "تلقائي (Auto)"),
                                    ] {
                                        if ui.radio(keyboard_layout == mode, ar(lbl)).clicked() {
                                            if let Some(s) = self.sessions.get_mut(&peer_id) {
                                                s.keyboard_layout = mode;
                                            }
                                        }
                                    }
                                    ui.separator();

                                    ui.strong(ar("اختصارات الويندوز والجلسة"));
                                    let send_combo = |key: &str, mods: Modifiers| {
                                        let _ = self.cmd_tx.send(UiCommand::SendControl {
                                            peer_id: peer_id.clone(),
                                            msg: P2pControlMessage::Input(InputEvent::KeyDown {
                                                key: key.to_string(),
                                                modifiers: mods,
                                            }),
                                        });
                                        let _ = self.cmd_tx.send(UiCommand::SendControl {
                                            peer_id: peer_id.clone(),
                                            msg: P2pControlMessage::Input(InputEvent::KeyUp {
                                                key: key.to_string(),
                                                modifiers: mods,
                                            }),
                                        });
                                    };
                                    let win_mod = Modifiers {
                                        meta: true,
                                        ..Default::default()
                                    };
                                    ui.horizontal_wrapped(|ui| {
                                        if ui.button("Win").clicked() {
                                            send_combo("LWin", Modifiers::default());
                                            close_menu = true;
                                        }
                                        if ui.button("Win + R").clicked() {
                                            send_combo("r", win_mod);
                                            close_menu = true;
                                        }
                                        if ui.button("Win + E").clicked() {
                                            send_combo("e", win_mod);
                                            close_menu = true;
                                        }
                                        if ui.button("Win + D").clicked() {
                                            send_combo("d", win_mod);
                                            close_menu = true;
                                        }
                                        if ui.button("Win + L").clicked() {
                                            send_combo("l", win_mod);
                                            close_menu = true;
                                        }
                                        if ui.button("Alt + Tab").clicked() {
                                            send_combo(
                                                "Tab",
                                                Modifiers {
                                                    alt: true,
                                                    ..Default::default()
                                                },
                                            );
                                            close_menu = true;
                                        }
                                        if ui.button("Ctrl+Shift+Esc").clicked() {
                                            send_combo(
                                                "Escape",
                                                Modifiers {
                                                    ctrl: true,
                                                    shift: true,
                                                    ..Default::default()
                                                },
                                            );
                                            close_menu = true;
                                        }
                                    });
                                    if permissions.allow_system_control {
                                        ui.separator();
                                        ui.strong(ar("أوامر النظام"));
                                        ui.horizontal(|ui| {
                                            if ui.button("Ctrl+Alt+Del").clicked() {
                                                let _ = self.cmd_tx.send(UiCommand::SendControl {
                                                    peer_id: peer_id.clone(),
                                                    msg: P2pControlMessage::CtrlAltDel,
                                                });
                                                close_menu = true;
                                            }
                                            if ui.button(ar("🔒 قفل الجهاز البعيد")).clicked() {
                                                let _ = self.cmd_tx.send(UiCommand::SendControl {
                                                    peer_id: peer_id.clone(),
                                                    msg: P2pControlMessage::LockSession,
                                                });
                                                close_menu = true;
                                            }
                                        });
                                    }
                                } else {
                                    ui.colored_label(
                                        ANYDESK_RED,
                                        ar("التحكم بالماوس ولوحة المفاتيح معطّل من المضيف."),
                                    );
                                }
                            }
                            ToolbarMenu::Tools => {
                                if (permissions.allow_terminal || permissions.allow_system_control)
                                    && ui.button(ar("💻 الطرفية الصامتة (Terminal)")).clicked()
                                {
                                    if let Some(s) = self.sessions.get_mut(&peer_id) {
                                        s.show_terminal_modal = !s.show_terminal_modal;
                                    }
                                    close_menu = true;
                                }
                                if permissions.allow_file_transfer
                                    && ui.button(ar("🖨 طباعة عن بُعد (Remote Print)")).clicked()
                                {
                                    if let Some(path_str) = self.selected_local_file.clone() {
                                        let path = self.local_dir.join(&path_str);
                                        if let Ok(data) = std::fs::read(&path) {
                                            if data.len() <= 10 * 1024 * 1024 {
                                                let _ = self.cmd_tx.send(UiCommand::SendControl {
                                                    peer_id: peer_id.clone(),
                                                    msg: P2pControlMessage::PrintFileRequest {
                                                        file_name: path_str,
                                                        data,
                                                    },
                                                });
                                                self.status_banner = Some("تم إرسال المستند للطباعة عن بُعد".into());
                                            } else {
                                                self.status_banner = Some("الملف أكبر من الحد المسموح للطباعة (10 MB)".into());
                                            }
                                        }
                                    } else {
                                        if let Some(s) = self.sessions.get_mut(&peer_id) {
                                            s.show_file_transfer_modal = true;
                                        }
                                        self.status_banner = Some("اختر ملفاً محلياً من مدير الملفات ثم اضغط طباعة عن بُعد".into());
                                    }
                                    close_menu = true;
                                }
                                if permissions.allow_file_transfer
                                    && ui.button(ar("📁 مدير الملفات")).clicked()
                                {
                                    let (was_open, rem_empty, rem_dir) = self
                                        .sessions
                                        .get(&peer_id)
                                        .map(|s| {
                                            (
                                                s.show_file_transfer_modal,
                                                s.remote_entries.is_empty(),
                                                s.remote_dir.clone(),
                                            )
                                        })
                                        .unwrap_or((false, true, String::new()));
                                    if let Some(s) = self.sessions.get_mut(&peer_id) {
                                        s.show_file_transfer_modal = !was_open;
                                    }
                                    if !was_open && rem_empty {
                                        let _ = self.cmd_tx.send(UiCommand::SendControl {
                                            peer_id: peer_id.clone(),
                                            msg: P2pControlMessage::ListDirRequest {
                                                path: rem_dir,
                                            },
                                        });
                                    }
                                    close_menu = true;
                                }
                                if permissions.allow_clipboard
                                    && ui.button(ar("📋 مزامنة الحافظة")).clicked()
                                {
                                    if let Some(s) = self.sessions.get_mut(&peer_id) {
                                        s.show_clipboard_modal = !s.show_clipboard_modal;
                                    }
                                    close_menu = true;
                                }
                                if ui.button(ar("💬 نافذة الدردشة")).clicked() {
                                    if let Some(s) = self.sessions.get_mut(&peer_id) {
                                        s.show_chat_panel = !s.show_chat_panel;
                                        if s.show_chat_panel {
                                            s.unread_chat_count = 0;
                                        }
                                    }
                                    close_menu = true;
                                }
                                if ui.button(ar("📊 إدارة النظام والتطبيقات")).clicked() {
                                    if let Some(s) = self.sessions.get_mut(&peer_id) {
                                        s.show_system_monitor = true;
                                    }
                                    let _ = self.cmd_tx.send(UiCommand::SendControl {
                                        peer_id: peer_id.clone(),
                                        msg: P2pControlMessage::GetSystemStatsRequest,
                                    });
                                    close_menu = true;
                                }
                                ui.separator();
                                let mut wb = whiteboard_active;
                                if ui.checkbox(&mut wb, ar("✏ تفعيل اللوح الأبيض")).changed() {
                                    if let Some(s) = self.sessions.get_mut(&peer_id) {
                                        s.whiteboard_active = wb;
                                    }
                                }
                                if ui.button(ar("مسح رسومات اللوح")).clicked() {
                                    if let Some(s) = self.sessions.get_mut(&peer_id) {
                                        s.whiteboard_strokes.clear();
                                    }
                                    let _ = self.cmd_tx.send(UiCommand::SendControl {
                                        peer_id: peer_id.clone(),
                                        msg: P2pControlMessage::WhiteboardClear,
                                    });
                                    close_menu = true;
                                }
                                if permissions.allow_audio {
                                    ui.separator();
                                    let mut muted = audio_muted;
                                    if ui
                                        .checkbox(&mut muted, ar("🔇 كتم صوت الجهاز البعيد"))
                                        .changed()
                                    {
                                        if let Some(s) = self.sessions.get_mut(&peer_id) {
                                            s.audio_muted = muted;
                                        }
                                        let _ = self.cmd_tx.send(UiCommand::SendControl {
                                            peer_id: peer_id.clone(),
                                            msg: P2pControlMessage::SetAudioMuted { muted },
                                        });
                                    }
                                }
                            }
                            ToolbarMenu::Permissions => {
                                let perm_row = |ui: &mut egui::Ui, label: &str, allowed: bool| {
                                    ui.horizontal(|ui| {
                                        ui.colored_label(
                                            if allowed { STATUS_GREEN } else { STATUS_RED },
                                            "●",
                                        );
                                        ui.label(ar(&format!(
                                            "{label}: {}",
                                            if allowed { "مفعّل" } else { "معطّل" }
                                        )));
                                    });
                                };
                                perm_row(ui, "التحكم بالماوس والكيبورد", permissions.allow_input);
                                perm_row(ui, "مزامنة الحافظة", permissions.allow_clipboard);
                                perm_row(ui, "نقل الملفات", permissions.allow_file_transfer);
                                perm_row(ui, "نقل الصوت", permissions.allow_audio);
                                perm_row(ui, "أوامر النظام", permissions.allow_system_control);
                            }
                        }
                    });
            });

        if close_menu {
            self.active_toolbar_menu = None;
        }
    }

}
