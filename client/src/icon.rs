use eframe::egui::IconData;
use std::sync::Arc;

/// Generates a crisp 64x64 RGBA application icon (coral-red rounded badge with
/// two interlocking white diamonds) for the window titlebar and Windows taskbar.
pub fn app_icon() -> Arc<IconData> {
    let size = 64usize;
    let mut rgba = vec![0u8; size * size * 4];

    for y in 0..size {
        for x in 0..size {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            let idx = (y * size + x) * 4;

            // Rounded square background (#EF443B)
            let dx = (fx - 32.0).abs() - 22.0;
            let dy = (fy - 32.0).abs() - 22.0;
            let dist = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - 8.0;

            if dist <= 0.0 {
                // Two interlocking white diamonds
                let d1 = ((fx - 26.0).abs() + (fy - 32.0).abs()) <= 13.0
                    && ((fx - 26.0).abs() + (fy - 32.0).abs()) >= 7.5;
                let d2 = ((fx - 38.0).abs() + (fy - 32.0).abs()) <= 13.0
                    && ((fx - 38.0).abs() + (fy - 32.0).abs()) >= 7.5;

                if d1 || d2 {
                    rgba[idx] = 255;
                    rgba[idx + 1] = 255;
                    rgba[idx + 2] = 255;
                    rgba[idx + 3] = 255;
                } else {
                    rgba[idx] = 239;
                    rgba[idx + 1] = 68;
                    rgba[idx + 2] = 59;
                    rgba[idx + 3] = 255;
                }
            }
        }
    }

    Arc::new(IconData {
        rgba,
        width: size as u32,
        height: size as u32,
    })
}
