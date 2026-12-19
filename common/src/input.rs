use serde::{Deserialize, Serialize};

/// Mouse buttons supported by remote input injection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

/// Modifier key state attached to keyboard events.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Modifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub meta: bool,
}

/// Remote mouse and keyboard events sent from the viewer to the host.
///
/// Coordinates `x` and `y` are normalized in `[0.0, 1.0]` relative to the
/// captured host display so different screen resolutions map accurately.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum InputEvent {
    MouseMove { x: f64, y: f64 },
    MouseDown { x: f64, y: f64, button: MouseButton },
    MouseUp { x: f64, y: f64, button: MouseButton },
    MouseWheel { delta_x: f64, delta_y: f64 },
    KeyDown { key: String, modifiers: Modifiers },
    KeyUp { key: String, modifiers: Modifiers },
    /// Safety event sent on disconnect/focus-loss to release any held keys.
    ReleaseAllKeys,
}

impl InputEvent {
    /// Clamps normalized pointer coordinates into `[0.0, 1.0]` to guard against
    /// out-of-bounds or NaN values from untrusted/malformed input.
    pub fn clamp_coords(mut self) -> Self {
        let clamp = |v: f64| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
        match &mut self {
            InputEvent::MouseMove { x, y }
            | InputEvent::MouseDown { x, y, .. }
            | InputEvent::MouseUp { x, y, .. } => {
                *x = clamp(*x);
                *y = clamp(*y);
            }
            InputEvent::MouseWheel { .. }
            | InputEvent::KeyDown { .. }
            | InputEvent::KeyUp { .. }
            | InputEvent::ReleaseAllKeys => {}
        }
        self
    }

    /// Maps normalized `(x, y)` in `[0.0, 1.0]` to absolute pixel coordinates `(px, py)`
    /// for a host screen of `(width, height)`.
    pub fn to_screen_pixels(x: f64, y: f64, width: u32, height: u32) -> (i32, i32) {
        let nx = if x.is_finite() { x.clamp(0.0, 1.0) } else { 0.0 };
        let ny = if y.is_finite() { y.clamp(0.0, 1.0) } else { 0.0 };
        let max_x = width.saturating_sub(1) as f64;
        let max_y = height.saturating_sub(1) as f64;
        ((nx * max_x).round() as i32, (ny * max_y).round() as i32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_event_roundtrip_and_clamp() {
        let ev = InputEvent::MouseMove { x: 1.4, y: -0.2 }.clamp_coords();
        assert_eq!(ev, InputEvent::MouseMove { x: 1.0, y: 0.0 });

        let json = serde_json::to_string(&ev).unwrap();
        let parsed: InputEvent = serde_json::from_str(&json).unwrap();
        assert_eq!(ev, parsed);
    }

    #[test]
    fn normalized_to_screen_pixels() {
        assert_eq!(InputEvent::to_screen_pixels(0.5, 0.5, 1920, 1080), (960, 540));
        assert_eq!(InputEvent::to_screen_pixels(1.0, 1.0, 1920, 1080), (1919, 1079));
        assert_eq!(InputEvent::to_screen_pixels(0.0, 0.0, 1920, 1080), (0, 0));
    }
}
