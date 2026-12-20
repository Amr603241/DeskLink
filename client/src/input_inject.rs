use common::InputEvent;
#[cfg(not(target_os = "windows"))]
use common::MouseButton;
#[cfg(not(target_os = "windows"))]
use enigo::{Axis, Button, Coordinate, Direction, Enigo, Key, Keyboard, Mouse, Settings};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use tracing::{debug, error, info, warn};

pub static HOST_RX_COUNT: AtomicU64 = AtomicU64::new(0);
pub static HOST_INJ_COUNT: AtomicU64 = AtomicU64::new(0);

/// Commands sent to the dedicated OS input injection thread.
#[derive(Debug, Clone)]
pub enum InputCommand {
    Event(InputEvent),
    CtrlAltDel,
    LockSession,
}

#[cfg(target_os = "windows")]
mod win_input {
    use common::MouseButton;
    use std::sync::atomic::Ordering;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct MouseInput {
        dx: i32,
        dy: i32,
        mouse_data: u32,
        dw_flags: u32,
        time: u32,
        dw_extra_info: usize,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct KeybdInput {
        w_vk: u16,
        w_scan: u16,
        dw_flags: u32,
        time: u32,
        dw_extra_info: usize,
    }

    #[repr(C)]
    union InputUnion {
        mi: MouseInput,
        ki: KeybdInput,
    }

    #[repr(C)]
    pub(super) struct Input {
        r#type: u32,
        u: InputUnion,
    }

    const INPUT_MOUSE: u32 = 0;
    const INPUT_KEYBOARD: u32 = 1;

    const MOUSEEVENTF_MOVE: u32 = 0x0001;
    const MOUSEEVENTF_LEFTDOWN: u32 = 0x0002;
    const MOUSEEVENTF_LEFTUP: u32 = 0x0004;
    const MOUSEEVENTF_RIGHTDOWN: u32 = 0x0008;
    const MOUSEEVENTF_RIGHTUP: u32 = 0x0010;
    const MOUSEEVENTF_MIDDLEDOWN: u32 = 0x0020;
    const MOUSEEVENTF_MIDDLEUP: u32 = 0x0040;
    const MOUSEEVENTF_WHEEL: u32 = 0x0800;
    const MOUSEEVENTF_HWHEEL: u32 = 0x01000;
    const MOUSEEVENTF_VIRTUALDESK: u32 = 0x4000;
    const MOUSEEVENTF_ABSOLUTE: u32 = 0x8000;

    const KEYEVENTF_EXTENDEDKEY: u32 = 0x0001;
    const KEYEVENTF_KEYUP: u32 = 0x0002;
    const KEYEVENTF_UNICODE: u32 = 0x0004;

    const SM_CXSCREEN: i32 = 0;
    const SM_CYSCREEN: i32 = 1;
    const SM_XVIRTUALSCREEN: i32 = 76;
    const SM_YVIRTUALSCREEN: i32 = 77;
    const SM_CXVIRTUALSCREEN: i32 = 78;
    const SM_CYVIRTUALSCREEN: i32 = 79;

    const VK_SHIFT: u16 = 0x10;
    const VK_CONTROL: u16 = 0x11;
    const VK_MENU: u16 = 0x12;
    const VK_ESCAPE: u16 = 0x1B;
    const VK_LWIN: u16 = 0x5B;
    const VK_RWIN: u16 = 0x5C;

    #[link(name = "user32")]
    extern "system" {
        fn SendInput(c_inputs: u32, p_inputs: *const Input, cb_size: i32) -> u32;
        fn GetSystemMetrics(n_index: i32) -> i32;
    }

    pub(super) fn norm_to_virtual_abs_with_metrics(
        norm_x: f32,
        norm_y: f32,
        primary_w: i32,
        primary_h: i32,
        vx: i32,
        vy: i32,
        vw: i32,
        vh: i32,
    ) -> (i32, i32) {
        let nx = norm_x.clamp(0.0, 1.0) as f64;
        let ny = norm_y.clamp(0.0, 1.0) as f64;
        let px = (nx * (primary_w.max(1) - 1) as f64).round() as i64;
        let py = (ny * (primary_h.max(1) - 1) as f64).round() as i64;
        let ax = (((px - vx as i64) * 65_535) / (vw.max(2) - 1) as i64).clamp(0, 65_535) as i32;
        let ay = (((py - vy as i64) * 65_535) / (vh.max(2) - 1) as i64).clamp(0, 65_535) as i32;
        (ax, ay)
    }

    fn norm_to_virtual_abs(norm_x: f32, norm_y: f32) -> (i32, i32) {
        // SAFETY: `GetSystemMetrics` is a stateless Win32 query taking integer metric constants.
        unsafe {
            let pw = GetSystemMetrics(SM_CXSCREEN).max(1);
            let ph = GetSystemMetrics(SM_CYSCREEN).max(1);
            let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(pw);
            let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(ph);
            norm_to_virtual_abs_with_metrics(norm_x, norm_y, pw, ph, vx, vy, vw, vh)
        }
    }

    fn send_single(input: &Input, log_always: bool, label: &str) -> u32 {
        // SAFETY: `input` points to a valid `#[repr(C)]` `Input` struct of size `size_of::<Input>()`.
        let sent = unsafe { SendInput(1, input, std::mem::size_of::<Input>() as i32) };
        if sent > 0 {
            super::HOST_INJ_COUNT.fetch_add(1, Ordering::Relaxed);
            if log_always {
                tracing::info!(label, sent, "SendInput ok");
            }
        } else {
            let err = std::io::Error::last_os_error();
            tracing::warn!(label, %err, "SendInput failed (returned 0)");
        }
        sent
    }

    pub fn move_mouse_abs(norm_x: f32, norm_y: f32) -> u32 {
        let (ax, ay) = norm_to_virtual_abs(norm_x, norm_y);
        let input = Input {
            r#type: INPUT_MOUSE,
            u: InputUnion {
                mi: MouseInput {
                    dx: ax,
                    dy: ay,
                    mouse_data: 0,
                    dw_flags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                    time: 0,
                    dw_extra_info: 0,
                },
            },
        };
        send_single(&input, false, "move_mouse_abs")
    }

    pub fn mouse_button(button: MouseButton, down: bool) -> u32 {
        let dw_flags = match (button, down) {
            (MouseButton::Left, true) => MOUSEEVENTF_LEFTDOWN,
            (MouseButton::Left, false) => MOUSEEVENTF_LEFTUP,
            (MouseButton::Right, true) => MOUSEEVENTF_RIGHTDOWN,
            (MouseButton::Right, false) => MOUSEEVENTF_RIGHTUP,
            (MouseButton::Middle, true) => MOUSEEVENTF_MIDDLEDOWN,
            (MouseButton::Middle, false) => MOUSEEVENTF_MIDDLEUP,
        };
        let input = Input {
            r#type: INPUT_MOUSE,
            u: InputUnion {
                mi: MouseInput {
                    dx: 0,
                    dy: 0,
                    mouse_data: 0,
                    dw_flags,
                    time: 0,
                    dw_extra_info: 0,
                },
            },
        };
        send_single(&input, true, "mouse_button")
    }

    pub fn mouse_wheel(delta_y: i32, horizontal: bool) {
        if delta_y == 0 {
            return;
        }
        let dw_flags = if horizontal {
            MOUSEEVENTF_HWHEEL
        } else {
            MOUSEEVENTF_WHEEL
        };
        let input = Input {
            r#type: INPUT_MOUSE,
            u: InputUnion {
                mi: MouseInput {
                    dx: 0,
                    dy: 0,
                    mouse_data: (delta_y * 120) as u32,
                    dw_flags,
                    time: 0,
                    dw_extra_info: 0,
                },
            },
        };
        send_single(&input, false, "mouse_wheel");
    }

    pub fn key_event(vk: u16, down: bool) -> u32 {
        let is_extended = matches!(
            vk,
            VK_LWIN | VK_RWIN | 0x21..=0x28 | 0x2D | 0x2E
        );
        let mut dw_flags = if down { 0 } else { KEYEVENTF_KEYUP };
        if is_extended {
            dw_flags |= KEYEVENTF_EXTENDEDKEY;
        }
        let input = Input {
            r#type: INPUT_KEYBOARD,
            u: InputUnion {
                ki: KeybdInput {
                    w_vk: vk,
                    w_scan: 0,
                    dw_flags,
                    time: 0,
                    dw_extra_info: 0,
                },
            },
        };
        send_single(&input, true, "key_event")
    }

    pub fn unicode_char(ch: char, down: bool) {
        let mut buf = [0u16; 2];
        for unit in ch.encode_utf16(&mut buf) {
            let input = Input {
                r#type: INPUT_KEYBOARD,
                u: InputUnion {
                    ki: KeybdInput {
                        w_vk: 0,
                        w_scan: *unit,
                        dw_flags: KEYEVENTF_UNICODE | if down { 0 } else { KEYEVENTF_KEYUP },
                        time: 0,
                        dw_extra_info: 0,
                    },
                },
            };
            send_single(&input, true, "unicode_char");
        }
    }

    pub fn name_to_vk(name: &str) -> Option<u16> {
        match name {
            "Enter" | "Return" => Some(0x0D),
            "Backspace" => Some(0x08),
            "Tab" => Some(0x09),
            "Escape" => Some(0x1B),
            "Space" | " " => Some(0x20),
            "Control" => Some(VK_CONTROL),
            "Alt" => Some(VK_MENU),
            "Shift" => Some(VK_SHIFT),
            "Meta" | "meta" | "Super" | "super" | "LWin" | "lwin" | "Win" | "win" => {
                Some(VK_LWIN)
            }
            "RWin" | "rwin" => Some(VK_RWIN),
            "ArrowUp" => Some(0x26),
            "ArrowDown" => Some(0x28),
            "ArrowLeft" => Some(0x25),
            "ArrowRight" => Some(0x27),
            "Delete" => Some(0x2E),
            "Home" => Some(0x24),
            "End" => Some(0x23),
            "PageUp" => Some(0x21),
            "PageDown" => Some(0x22),
            "CapsLock" => Some(0x14),
            "f1" | "F1" => Some(0x70),
            "f2" | "F2" => Some(0x71),
            "f3" | "F3" => Some(0x72),
            "f4" | "F4" => Some(0x73),
            "f5" | "F5" => Some(0x74),
            "f6" | "F6" => Some(0x75),
            "f7" | "F7" => Some(0x76),
            "f8" | "F8" => Some(0x77),
            "f9" | "F9" => Some(0x78),
            "f10" | "F10" => Some(0x79),
            "f11" | "F11" => Some(0x7A),
            "f12" | "F12" => Some(0x7B),
            other => {
                let mut chars = other.chars();
                let ch = chars.next()?;
                if chars.next().is_some() {
                    return None;
                }
                match ch {
                    'a'..='z' => Some((ch as u8 - b'a' + b'A') as u16),
                    'A'..='Z' | '0'..='9' => Some(ch as u16),
                    _ => None,
                }
            }
        }
    }

    pub fn release_all_keys() {
        for vk in [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN] {
            key_event(vk, false);
        }
        for btn in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
            mouse_button(btn, false);
        }
    }

    pub fn ctrl_shift_esc() {
        key_event(VK_CONTROL, true);
        key_event(VK_SHIFT, true);
        key_event(VK_ESCAPE, true);
        key_event(VK_ESCAPE, false);
        key_event(VK_SHIFT, false);
        key_event(VK_CONTROL, false);
    }
}

/// Direct Windows `SendInput` smoke test (moves mouse cursor to center of primary monitor).
pub fn test_local_mouse_nudge() -> Result<u32, String> {
    #[cfg(target_os = "windows")]
    {
        Ok(win_input::move_mouse_abs(0.5, 0.5))
    }
    #[cfg(not(target_os = "windows"))]
    {
        Ok(0)
    }
}

/// Spawns a dedicated OS thread for input injection. Events are ignored unless `allow_input` is `true`.
pub fn spawn_input_thread(
    rx: mpsc::Receiver<InputCommand>,
    allow_input: Arc<AtomicBool>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            run_input_loop(rx, allow_input);
        }));
        if let Err(err) = res {
            error!(?err, "Input injection thread panicked and was caught safely");
        }
    })
}

fn run_input_loop(rx: mpsc::Receiver<InputCommand>, allow_input: Arc<AtomicBool>) {
    #[cfg(not(target_os = "windows"))]
    let mut enigo = match Enigo::new(&Settings::default()) {
        Ok(e) => e,
        Err(err) => {
            error!(%err, "Failed to initialize Enigo input controller");
            return;
        }
    };

    #[cfg(not(target_os = "windows"))]
    let (screen_w, screen_h) = match enigo.main_display() {
        Ok((w, h)) if w > 0 && h > 0 => (w as u32, h as u32),
        _ => (1920, 1080),
    };

    while let Ok(cmd) = rx.recv() {
        match cmd {
            InputCommand::Event(event) => {
                let event = event.clamp_coords();
                if matches!(event, InputEvent::ReleaseAllKeys) {
                    #[cfg(target_os = "windows")]
                    win_input::release_all_keys();
                    #[cfg(not(target_os = "windows"))]
                    release_all_keys_enigo(&mut enigo);
                    continue;
                }
                if !allow_input.load(Ordering::Relaxed) {
                    warn!(?event, "Ignoring remote input because allow_input is false");
                    continue;
                }
                if !matches!(event, InputEvent::MouseMove { .. }) {
                    info!(?event, "run_input_loop applying remote input");
                }
                #[cfg(target_os = "windows")]
                apply_event_windows(event);
                #[cfg(not(target_os = "windows"))]
                apply_event_enigo(&mut enigo, event, screen_w, screen_h);
            }
            InputCommand::CtrlAltDel => {
                if !allow_input.load(Ordering::Relaxed) {
                    continue;
                }
                #[cfg(target_os = "windows")]
                win_input::ctrl_shift_esc();
            }
            InputCommand::LockSession => {
                if !allow_input.load(Ordering::Relaxed) {
                    continue;
                }
                #[cfg(target_os = "windows")]
                {
                    let _ = std::process::Command::new("rundll32.exe")
                        .args(["user32.dll,LockWorkStation"])
                        .spawn();
                }
            }
        }
    }

    #[cfg(target_os = "windows")]
    win_input::release_all_keys();
    #[cfg(not(target_os = "windows"))]
    release_all_keys_enigo(&mut enigo);
    debug!("Input injection thread stopped");
}

#[cfg(target_os = "windows")]
fn apply_event_windows(event: InputEvent) {
    match event {
        InputEvent::MouseMove { x, y } => {
            win_input::move_mouse_abs(x as f32, y as f32);
        }
        InputEvent::MouseDown { x, y, button } => {
            win_input::move_mouse_abs(x as f32, y as f32);
            win_input::mouse_button(button, true);
        }
        InputEvent::MouseUp { x, y, button } => {
            win_input::move_mouse_abs(x as f32, y as f32);
            win_input::mouse_button(button, false);
        }
        InputEvent::MouseWheel { delta_x, delta_y } => {
            let dy = wheel_steps(delta_y);
            let dx = wheel_steps(delta_x);
            win_input::mouse_wheel(dy, false);
            win_input::mouse_wheel(dx, true);
        }
        InputEvent::KeyDown { key, modifiers } => {
            if modifiers.ctrl {
                win_input::key_event(0x11, true);
            }
            if modifiers.alt {
                win_input::key_event(0x12, true);
            }
            if modifiers.shift {
                win_input::key_event(0x10, true);
            }
            if modifiers.meta {
                win_input::key_event(0x5B, true);
            }
            if let Some(vk) = win_input::name_to_vk(&key) {
                win_input::key_event(vk, true);
            } else {
                let mut chars = key.chars();
                if let (Some(ch), None) = (chars.next(), chars.next()) {
                    win_input::unicode_char(ch, true);
                }
            }
        }
        InputEvent::KeyUp { key, modifiers } => {
            if let Some(vk) = win_input::name_to_vk(&key) {
                win_input::key_event(vk, false);
            } else {
                let mut chars = key.chars();
                if let (Some(ch), None) = (chars.next(), chars.next()) {
                    win_input::unicode_char(ch, false);
                }
            }
            if modifiers.meta {
                win_input::key_event(0x5B, false);
            }
            if modifiers.shift {
                win_input::key_event(0x10, false);
            }
            if modifiers.alt {
                win_input::key_event(0x12, false);
            }
            if modifiers.ctrl {
                win_input::key_event(0x11, false);
            }
        }
        InputEvent::ReleaseAllKeys => win_input::release_all_keys(),
    }
}

fn wheel_steps(delta: f64) -> i32 {
    if delta.abs() <= 0.01 {
        return 0;
    }
    let steps = (delta / 20.0).round() as i32;
    if steps == 0 {
        delta.signum() as i32
    } else {
        steps
    }
}

#[cfg(not(target_os = "windows"))]
fn apply_event_enigo(enigo: &mut Enigo, event: InputEvent, screen_w: u32, screen_h: u32) {
    match event {
        InputEvent::MouseMove { x, y } => {
            let (px, py) = InputEvent::to_screen_pixels(x, y, screen_w, screen_h);
            let _ = enigo.move_mouse(px, py, Coordinate::Abs);
        }
        InputEvent::MouseDown { x, y, button } => {
            let (px, py) = InputEvent::to_screen_pixels(x, y, screen_w, screen_h);
            let _ = enigo.move_mouse(px, py, Coordinate::Abs);
            let _ = enigo.button(map_button_enigo(button), Direction::Press);
        }
        InputEvent::MouseUp { x, y, button } => {
            let (px, py) = InputEvent::to_screen_pixels(x, y, screen_w, screen_h);
            let _ = enigo.move_mouse(px, py, Coordinate::Abs);
            let _ = enigo.button(map_button_enigo(button), Direction::Release);
        }
        InputEvent::MouseWheel { delta_x, delta_y } => {
            let dy = wheel_steps(delta_y);
            let dx = wheel_steps(delta_x);
            if dy != 0 {
                let _ = enigo.scroll(dy, Axis::Vertical);
            }
            if dx != 0 {
                let _ = enigo.scroll(dx, Axis::Horizontal);
            }
        }
        InputEvent::KeyDown { key, .. } => {
            if let Some(ch) = key.chars().next() {
                let _ = enigo.key(Key::Unicode(ch), Direction::Press);
            }
        }
        InputEvent::KeyUp { key, .. } => {
            if let Some(ch) = key.chars().next() {
                let _ = enigo.key(Key::Unicode(ch), Direction::Release);
            }
        }
        InputEvent::ReleaseAllKeys => release_all_keys_enigo(enigo),
    }
}

#[cfg(not(target_os = "windows"))]
fn map_button_enigo(button: MouseButton) -> Button {
    match button {
        MouseButton::Left => Button::Left,
        MouseButton::Right => Button::Right,
        MouseButton::Middle => Button::Middle,
    }
}

#[cfg(not(target_os = "windows"))]
fn release_all_keys_enigo(enigo: &mut Enigo) {
    for key in [Key::Control, Key::Alt, Key::Shift, Key::Meta] {
        let _ = enigo.key(key, Direction::Release);
    }
    for btn in [Button::Left, Button::Right, Button::Middle] {
        let _ = enigo.button(btn, Direction::Release);
    }
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::win_input;

    #[test]
    fn win64_input_struct_is_40_bytes() {
        assert_eq!(std::mem::size_of::<win_input::Input>(), 40);
    }

    #[test]
    fn normalized_to_virtual_abs_clamps_and_maps() {
        assert_eq!(
            win_input::norm_to_virtual_abs_with_metrics(0.0, 0.0, 1920, 1080, 0, 0, 1920, 1080),
            (0, 0)
        );
        assert_eq!(
            win_input::norm_to_virtual_abs_with_metrics(1.0, 1.0, 1920, 1080, 0, 0, 1920, 1080),
            (65_535, 65_535)
        );
        let (mx, my) = win_input::norm_to_virtual_abs_with_metrics(
            0.5, 0.5, 1920, 1080, 0, 0, 1920, 1080,
        );
        assert!((mx - 32_767).abs() <= 40);
        assert!((my - 32_767).abs() <= 40);
        assert_eq!(
            win_input::norm_to_virtual_abs_with_metrics(-0.5, 2.0, 1920, 1080, 0, 0, 1920, 1080),
            (0, 65_535)
        );
    }

    #[test]
    fn win_key_names_map_to_lwin_and_rwin() {
        assert_eq!(win_input::name_to_vk("LWin"), Some(0x5B));
        assert_eq!(win_input::name_to_vk("Win"), Some(0x5B));
        assert_eq!(win_input::name_to_vk("Meta"), Some(0x5B));
        assert_eq!(win_input::name_to_vk("Super"), Some(0x5B));
        assert_eq!(win_input::name_to_vk("RWin"), Some(0x5C));
    }
}
