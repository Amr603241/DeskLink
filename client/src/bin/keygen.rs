#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![allow(dead_code)]

#[path = "../arabic.rs"]
mod arabic;
#[path = "../license.rs"]
mod license;

use arabic::ar;
use base64::{engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD}, Engine as _};
use eframe::egui;
use license::{LicensePayload, LicenseTier};
use ring::rand::SystemRandom;
use ring::signature::{Ed25519KeyPair, KeyPair};

/// Loads the Ed25519 PKCS#8 private key from `DESKLINK_VENDOR_PKCS8` (Base64)
/// or from a local `vendor_key.pem` file (ignored by `.gitignore`).
fn load_vendor_pkcs8() -> Result<Vec<u8>, String> {
    if let Ok(b64) = std::env::var("DESKLINK_VENDOR_PKCS8") {
        let trimmed = b64.trim();
        if !trimmed.is_empty() {
            return STANDARD
                .decode(trimmed)
                .or_else(|_| URL_SAFE_NO_PAD.decode(trimmed))
                .map_err(|_| "DESKLINK_VENDOR_PKCS8 غير صالح (Base64)".to_string());
        }
    }

    let candidates = [
        std::path::PathBuf::from("vendor_key.pem"),
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("vendor_key.pem")))
            .unwrap_or_else(|| std::path::PathBuf::from("vendor_key.pem")),
    ];
    for path in candidates {
        if let Ok(raw) = std::fs::read_to_string(&path) {
            let b64: String = raw
                .lines()
                .filter(|l| !l.trim().starts_with("-----") && !l.trim().is_empty())
                .collect();
            if !b64.is_empty() {
                return STANDARD
                    .decode(b64.trim())
                    .or_else(|_| URL_SAFE_NO_PAD.decode(b64.trim()))
                    .map_err(|_| format!("محتوى {} غير صالح (Base64)", path.display()));
            }
        }
    }

    Err("لم يتم العثور على المفتاح الخاص: ضع DESKLINK_VENDOR_PKCS8 أو ملف vendor_key.pem".into())
}

fn sign_license_key(pkcs8: &[u8], payload: &LicensePayload) -> Result<String, String> {
    let kp = Ed25519KeyPair::from_pkcs8(pkcs8)
        .map_err(|e| format!("Invalid PKCS#8 keypair: {e:?}"))?;
    let json = serde_json::to_vec(payload).map_err(|e| e.to_string())?;
    let payload_b64 = URL_SAFE_NO_PAD.encode(&json);
    let msg = format!("DSK2.{payload_b64}");
    let sig = kp.sign(msg.as_bytes());
    let sig_b64 = URL_SAFE_NO_PAD.encode(sig.as_ref());
    Ok(format!("DSK2.{payload_b64}.{sig_b64}"))
}

fn generate_new_keypair() {
    let rng = SystemRandom::new();
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).expect("keygen");
    let kp = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).expect("parse");
    println!("PUBLIC={:?}", kp.public_key().as_ref());
    println!("DESKLINK_VENDOR_PKCS8={}", STANDARD.encode(pkcs8.as_ref()));
}

fn default_license_id() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() % 100_000)
        .unwrap_or(10001);
    format!("LIC-2026-{secs:05}")
}

fn configure_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    for (name, path) in [
        ("segoe_ui", "C:\\Windows\\Fonts\\segoeui.ttf"),
        ("tahoma", "C:\\Windows\\Fonts\\tahoma.ttf"),
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert(name.to_owned(), egui::FontData::from_owned(bytes));
            if let Some(family) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
                family.insert(0, name.to_owned());
            }
        }
    }
    ctx.set_fonts(fonts);
}

struct KeygenApp {
    tier: LicenseTier,
    holder: String,
    lifetime: bool,
    expires_input: String,
    max_devices: u32,
    max_sessions: u32,
    hardware_id: String,
    generated_key: String,
    feedback: Option<(bool, String)>,
}

impl Default for KeygenApp {
    fn default() -> Self {
        Self {
            tier: LicenseTier::Pro,
            holder: "DeskLink Customer".into(),
            lifetime: false,
            expires_input: "20281231".into(),
            max_devices: 5,
            max_sessions: 5,
            hardware_id: String::new(),
            generated_key: String::new(),
            feedback: None,
        }
    }
}

impl eframe::App for KeygenApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let red = egui::Color32::from_rgb(239, 68, 59);
        let green = egui::Color32::from_rgb(46, 160, 67);

        egui::TopBottomPanel::top("keygen_header")
            .frame(egui::Frame::none().fill(red).inner_margin(egui::Margin::symmetric(16.0, 12.0)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.strong(
                        egui::RichText::new("DeskLink KeyGen")
                            .color(egui::Color32::WHITE)
                            .size(18.0),
                    );
                    ui.label(
                        egui::RichText::new("Ed25519")
                            .color(egui::Color32::from_rgb(255, 220, 215))
                            .size(12.0),
                    );
                });
            });

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(6.0);
            egui::Grid::new("keygen_form")
                .num_columns(2)
                .spacing([14.0, 10.0])
                .show(ui, |ui| {
                    ui.label(ar("نوع الترخيص:"));
                    ui.horizontal(|ui| {
                        if ui
                            .selectable_label(self.tier == LicenseTier::Pro, "DeskLink Pro")
                            .clicked()
                        {
                            self.tier = LicenseTier::Pro;
                            self.max_devices = 5;
                            self.max_sessions = 5;
                        }
                        if ui
                            .selectable_label(
                                self.tier == LicenseTier::Enterprise,
                                "DeskLink Enterprise",
                            )
                            .clicked()
                        {
                            self.tier = LicenseTier::Enterprise;
                            self.max_devices = 100;
                            self.max_sessions = 99;
                        }
                    });
                    ui.end_row();

                    ui.label(ar("اسم المرخّص له:"));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.holder)
                            .desired_width(260.0),
                    );
                    ui.end_row();

                    ui.label(ar("الصلاحية:"));
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut self.lifetime, ar("مدى الحياة"));
                        if !self.lifetime {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.expires_input)
                                    .desired_width(110.0)
                                    .hint_text("YYYYMMDD"),
                            );
                        }
                    });
                    ui.end_row();

                    ui.label(ar("عدد الأجهزة:"));
                    ui.add(egui::DragValue::new(&mut self.max_devices).range(1..=1000));
                    ui.end_row();

                    ui.label(ar("الجلسات المتزامنة (max_sessions):"));
                    ui.add(egui::DragValue::new(&mut self.max_sessions).range(1..=999));
                    ui.end_row();

                    ui.label(ar("قفل بصمة الجهاز (اختياري):"));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.hardware_id)
                            .desired_width(260.0)
                            .hint_text("HW-XXXXXXXXXXXX"),
                    );
                    ui.end_row();
                });

            ui.add_space(12.0);
            ui.horizontal(|ui| {
                let gen_btn = egui::Button::new(
                    egui::RichText::new(ar("توليد مفتاح الترخيص"))
                        .color(egui::Color32::WHITE),
                )
                .fill(red);
                if ui.add(gen_btn).clicked() {
                    let expires = if self.lifetime {
                        0
                    } else {
                        match self.expires_input.trim().parse::<u32>() {
                            Ok(v) if self.expires_input.trim().len() == 8 => v,
                            _ => {
                                self.feedback = Some((
                                    false,
                                    "أدخل تاريخاً صحيحاً بصيغة YYYYMMDD مثل 20281231".into(),
                                ));
                                return;
                            }
                        }
                    };
                    let hw = self.hardware_id.trim();
                    let payload = LicensePayload {
                        id: default_license_id(),
                        holder: if self.holder.trim().is_empty() {
                            "DeskLink User".into()
                        } else {
                            self.holder.trim().to_string()
                        },
                        tier: self.tier,
                        expires_yyyymmdd: expires,
                        max_devices: self.max_devices,
                        max_sessions: Some(self.max_sessions),
                        hardware_id: if hw.is_empty() {
                            None
                        } else {
                            Some(hw.to_uppercase())
                        },
                    };
                    match load_vendor_pkcs8().and_then(|pkcs8| sign_license_key(&pkcs8, &payload)) {
                        Ok(key) => {
                            self.generated_key = key;
                            self.feedback =
                                Some((true, "تم توليد المفتاح وتوقيعه بنجاح".into()));
                        }
                        Err(err) => {
                            self.feedback = Some((false, err));
                        }
                    }
                }

                let copy_btn = egui::Button::new(
                    egui::RichText::new(ar("نسخ المفتاح"))
                        .color(egui::Color32::WHITE),
                )
                .fill(green);
                if ui
                    .add_enabled(!self.generated_key.is_empty(), copy_btn)
                    .clicked()
                {
                    ctx.copy_text(self.generated_key.clone());
                    self.feedback = Some((true, "تم نسخ المفتاح إلى الحافظة".into()));
                }
            });

            ui.add_space(10.0);
            ui.label(ar("المفتاح الناتج:"));
            ui.add(
                egui::TextEdit::multiline(&mut self.generated_key)
                    .desired_rows(4)
                    .desired_width(ui.available_width())
                    .interactive(true),
            );

            if let Some((ok, msg)) = &self.feedback {
                ui.add_space(6.0);
                ui.colored_label(if *ok { green } else { red }, ar(msg));
            }
        });
    }
}

fn run_gui() {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([480.0, 400.0])
            .with_resizable(false),
        ..Default::default()
    };
    let _ = eframe::run_native(
        "DeskLink KeyGen",
        options,
        Box::new(|cc| {
            cc.egui_ctx.set_visuals(egui::Visuals::light());
            configure_fonts(&cc.egui_ctx);
            Ok(Box::new(KeygenApp::default()))
        }),
    );
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() == 1 {
        run_gui();
        return;
    }

    if args.iter().any(|a| a == "--gen-keypair") {
        generate_new_keypair();
        return;
    }

    let mut tier = LicenseTier::Pro;
    let mut holder = "DeskLink User".to_string();
    let mut expires: u32 = 20281231;
    let mut max_devices: Option<u32> = None;
    let mut hardware_id: Option<String> = None;
    let mut id: Option<String> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--tier" if i + 1 < args.len() => {
                tier = match args[i + 1].to_lowercase().as_str() {
                    "ent" | "enterprise" => LicenseTier::Enterprise,
                    _ => LicenseTier::Pro,
                };
                i += 2;
            }
            "--holder" if i + 1 < args.len() => {
                holder = args[i + 1].clone();
                i += 2;
            }
            "--expires" if i + 1 < args.len() => {
                let v = args[i + 1].to_lowercase();
                expires = if v == "lifetime" || v == "0" {
                    0
                } else {
                    v.parse().unwrap_or(20281231)
                };
                i += 2;
            }
            "--devices" if i + 1 < args.len() => {
                max_devices = args[i + 1].parse().ok();
                i += 2;
            }
            "--hw" if i + 1 < args.len() => {
                hardware_id = Some(args[i + 1].trim().to_uppercase());
                i += 2;
            }
            "--id" if i + 1 < args.len() => {
                id = Some(args[i + 1].clone());
                i += 2;
            }
            pos if !pos.starts_with('-') => {
                if pos.eq_ignore_ascii_case("ent") || pos.eq_ignore_ascii_case("enterprise") {
                    tier = LicenseTier::Enterprise;
                } else if let Ok(d) = pos.parse::<u32>() {
                    expires = d;
                }
                i += 1;
            }
            _ => {
                i += 1;
            }
        }
    }

    let default_devices = match tier {
        LicenseTier::Free => 1,
        LicenseTier::Pro => 5,
        LicenseTier::Enterprise => 100,
    };

    let payload = LicensePayload {
        id: id.unwrap_or_else(default_license_id),
        holder,
        tier,
        expires_yyyymmdd: expires,
        max_devices: max_devices.unwrap_or(default_devices),
        max_sessions: None,
        hardware_id,
    };

    match load_vendor_pkcs8().and_then(|pkcs8| sign_license_key(&pkcs8, &payload)) {
        Ok(key) => println!("{key}"),
        Err(e) => {
            eprintln!("Error: {e}");
            std::process::exit(1);
        }
    }
}
