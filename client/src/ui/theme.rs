use crate::app::WhiteboardTool;
use eframe::egui;

pub(crate) const ANYDESK_RED: egui::Color32 = egui::Color32::from_rgb(239, 68, 59);
pub(crate) const STATUS_GREEN: egui::Color32 = egui::Color32::from_rgb(46, 160, 67);
pub(crate) const STATUS_YELLOW: egui::Color32 = egui::Color32::from_rgb(227, 179, 65);
pub(crate) const STATUS_RED: egui::Color32 = egui::Color32::from_rgb(239, 68, 59);

pub(crate) const CARD_PALETTE: [egui::Color32; 4] = [
    egui::Color32::from_rgb(214, 108, 42),  // Orange
    egui::Color32::from_rgb(208, 52, 132),  // Pink/Magenta
    egui::Color32::from_rgb(108, 182, 206), // Sky-Blue
    egui::Color32::from_rgb(12, 72, 148),   // Deep-Blue
];

pub(crate) fn configure_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    for (name, path) in [
        ("arial", "C:\\Windows\\Fonts\\arial.ttf"),
        ("segoe_ui", "C:\\Windows\\Fonts\\segoeui.ttf"),
        ("tahoma", "C:\\Windows\\Fonts\\tahoma.ttf"),
        ("noto_ar", "/usr/share/fonts/truetype/noto/NotoSansArabic-Regular.ttf"),
        ("mac_arial", "/System/Library/Fonts/Supplemental/Arial.ttf"),
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert(name.to_owned(), egui::FontData::from_owned(bytes));
            if let Some(family) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
                family.insert(0, name.to_owned());
            }
            if let Some(family) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
                family.insert(0, name.to_owned());
            }
        }
    }
    ctx.set_fonts(fonts);
}

pub(crate) fn apply_anydesk_theme(ctx: &egui::Context, dark_mode: bool) {
    let mut visuals = if dark_mode {
        let mut v = egui::Visuals::dark();
        v.window_fill = egui::Color32::from_rgb(22, 24, 29);
        v.panel_fill = egui::Color32::from_rgb(26, 29, 36);
        v.faint_bg_color = egui::Color32::from_rgb(32, 36, 44);
        v.extreme_bg_color = egui::Color32::from_rgb(18, 20, 25);
        v.widgets.inactive.bg_stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(56, 60, 72));
        v.widgets.hovered.bg_stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(95, 102, 120));
        v
    } else {
        let mut v = egui::Visuals::light();
        v.window_fill = egui::Color32::from_rgb(246, 247, 250);
        v.panel_fill = egui::Color32::from_rgb(255, 255, 255);
        v.faint_bg_color = egui::Color32::from_rgb(240, 242, 246);
        v.widgets.inactive.bg_stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(212, 216, 224));
        v.widgets.hovered.bg_stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(165, 172, 186));
        v
    };
    visuals.widgets.noninteractive.rounding = egui::Rounding::same(6.0);
    visuals.widgets.inactive.rounding = egui::Rounding::same(6.0);
    visuals.widgets.hovered.rounding = egui::Rounding::same(6.0);
    visuals.widgets.active.rounding = egui::Rounding::same(6.0);
    visuals.selection.bg_fill = ANYDESK_RED;
    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    ctx.set_style(style);
}

pub(crate) fn egui_key_name(key: egui::Key) -> Option<String> {
    let s = match key {
        egui::Key::Enter => "Enter",
        egui::Key::Backspace => "Backspace",
        egui::Key::Tab => "Tab",
        egui::Key::Escape => "Escape",
        egui::Key::Space => "Space",
        egui::Key::ArrowUp => "ArrowUp",
        egui::Key::ArrowDown => "ArrowDown",
        egui::Key::ArrowLeft => "ArrowLeft",
        egui::Key::ArrowRight => "ArrowRight",
        egui::Key::Delete => "Delete",
        egui::Key::Home => "Home",
        egui::Key::End => "End",
        egui::Key::PageUp => "PageUp",
        egui::Key::PageDown => "PageDown",
        egui::Key::Minus => "-",
        egui::Key::Plus | egui::Key::Equals => "=",
        egui::Key::Comma => ",",
        egui::Key::Period => ".",
        egui::Key::Slash => "/",
        egui::Key::Backslash => "\\",
        egui::Key::Semicolon => ";",
        egui::Key::Quote => "'",
        egui::Key::OpenBracket => "[",
        egui::Key::CloseBracket => "]",
        egui::Key::Backtick => "`",
        other => return Some(other.name().to_lowercase()),
    };
    Some(s.to_string())
}

pub(crate) fn build_annotation_points(tool: WhiteboardTool, raw: &[(f32, f32)]) -> Vec<(f32, f32)> {
    if raw.len() < 2 {
        return raw.to_vec();
    }
    match tool {
        WhiteboardTool::Freehand => raw.to_vec(),
        WhiteboardTool::Rect => {
            let (x0, y0) = raw[0];
            let (x1, y1) = raw[raw.len() - 1];
            vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1), (x0, y0)]
        }
        WhiteboardTool::Arrow => {
            let (x0, y0) = raw[0];
            let (x1, y1) = raw[raw.len() - 1];
            let dx = x1 - x0;
            let dy = y1 - y0;
            let len = (dx * dx + dy * dy).sqrt().max(0.001);
            let ux = dx / len;
            let uy = dy / len;
            let head = 0.025_f32.min(len * 0.35);
            let left = (
                (x1 - head * (ux * 0.85 - uy * 0.5)).clamp(0.0, 1.0),
                (y1 - head * (uy * 0.85 + ux * 0.5)).clamp(0.0, 1.0),
            );
            let right = (
                (x1 - head * (ux * 0.85 + uy * 0.5)).clamp(0.0, 1.0),
                (y1 - head * (uy * 0.85 - ux * 0.5)).clamp(0.0, 1.0),
            );
            vec![(x0, y0), (x1, y1), left, (x1, y1), right]
        }
        WhiteboardTool::Laser => raw.to_vec(),
    }
}

pub(crate) fn push_clipboard_history(history: &mut Vec<String>, text: String) {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return;
    }
    history.retain(|x| x != &text);
    history.insert(0, text);
    if history.len() > 20 {
        history.truncate(20);
    }
}
