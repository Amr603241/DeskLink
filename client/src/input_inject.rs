use common::{InputEvent, MouseButton};
use enigo::{Axis, Button, Coordinate, Direction, Enigo, Key, Keyboard, Mouse, Settings};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use tracing::{debug, error, warn};

/// Commands sent to the dedicated OS input injection thread.
#[derive(Debug, Clone)]
pub enum InputCommand {
    Event(InputEvent),
    CtrlAltDel,
    LockSession,
}

/// Spawns a dedicated OS thread owning `enigo::Enigo` so OS input handles never
/// cross thread boundaries. Events are ignored unless `allow_input` is `true`.
pub fn spawn_input_thread(
    rx: mpsc::Receiver<InputCommand>,
    allow_input: Arc<AtomicBool>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut enigo = match Enigo::new(&Settings::default()) {
            Ok(e) => e,
            Err(err) => {
                error!(%err, "Failed to initialize Enigo input controller");
                return;
            }
        };

        let (screen_w, screen_h) = match enigo.main_display() {
            Ok((w, h)) if w > 0 && h > 0 => (w as u32, h as u32),
            _ => (1920, 1080),
        };

        while let Ok(cmd) = rx.recv() {
            match cmd {
                InputCommand::Event(event) => {
                    let event = event.clamp_coords();
                    if matches!(event, InputEvent::ReleaseAllKeys) {
                        release_all_keys(&mut enigo);
                        continue;
                    }
                    if !allow_input.load(Ordering::Relaxed) {
                        continue;
                    }
                    apply_event(&mut enigo, event, screen_w, screen_h);
                }
                InputCommand::CtrlAltDel => {
                    if !allow_input.load(Ordering::Relaxed) {
                        continue;
                    }
                    // Note: Windows blocks unprivileged SendInput from triggering the SAS
                    // (Ctrl+Alt+Del) screen directly; Ctrl+Shift+Esc opens Task Manager
                    // reliably in user-mode sessions.
                    let _ = enigo.key(Key::Control, Direction::Press);
                    let _ = enigo.key(Key::Shift, Direction::Press);
                    let _ = enigo.key(Key::Escape, Direction::Click);
                    let _ = enigo.key(Key::Shift, Direction::Release);
                    let _ = enigo.key(Key::Control, Direction::Release);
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

        release_all_keys(&mut enigo);
        debug!("Input injection thread stopped");
    })
}

fn apply_event(enigo: &mut Enigo, event: InputEvent, screen_w: u32, screen_h: u32) {
    match event {
        InputEvent::MouseMove { x, y } => {
            let (px, py) = InputEvent::to_screen_pixels(x, y, screen_w, screen_h);
            if let Err(err) = enigo.move_mouse(px, py, Coordinate::Abs) {
                warn!(%err, "move_mouse failed");
            }
        }
        InputEvent::MouseDown { x, y, button } => {
            let (px, py) = InputEvent::to_screen_pixels(x, y, screen_w, screen_h);
            let _ = enigo.move_mouse(px, py, Coordinate::Abs);
            let _ = enigo.button(map_button(button), Direction::Press);
        }
        InputEvent::MouseUp { x, y, button } => {
            let (px, py) = InputEvent::to_screen_pixels(x, y, screen_w, screen_h);
            let _ = enigo.move_mouse(px, py, Coordinate::Abs);
            let _ = enigo.button(map_button(button), Direction::Release);
        }
        InputEvent::MouseWheel { delta_x, delta_y } => {
            let dy = (delta_y / 20.0).round() as i32;
            let dx = (delta_x / 20.0).round() as i32;
            if dy != 0 {
                let _ = enigo.scroll(dy, Axis::Vertical);
            }
            if dx != 0 {
                let _ = enigo.scroll(dx, Axis::Horizontal);
            }
        }
        InputEvent::KeyDown { key, .. } => {
            if let Some(mapped) = map_key(&key) {
                let _ = enigo.key(mapped, Direction::Press);
            }
        }
        InputEvent::KeyUp { key, .. } => {
            if let Some(mapped) = map_key(&key) {
                let _ = enigo.key(mapped, Direction::Release);
            }
        }
        InputEvent::ReleaseAllKeys => release_all_keys(enigo),
    }
}

fn release_all_keys(enigo: &mut Enigo) {
    for key in [Key::Control, Key::Alt, Key::Shift, Key::Meta] {
        let _ = enigo.key(key, Direction::Release);
    }
    for btn in [Button::Left, Button::Right, Button::Middle] {
        let _ = enigo.button(btn, Direction::Release);
    }
}

fn map_button(button: MouseButton) -> Button {
    match button {
        MouseButton::Left => Button::Left,
        MouseButton::Right => Button::Right,
        MouseButton::Middle => Button::Middle,
    }
}

fn map_key(name: &str) -> Option<Key> {
    match name {
        "Enter" | "Return" => Some(Key::Return),
        "Backspace" => Some(Key::Backspace),
        "Tab" => Some(Key::Tab),
        "Escape" => Some(Key::Escape),
        "Space" | " " => Some(Key::Space),
        "Control" => Some(Key::Control),
        "Alt" => Some(Key::Alt),
        "Shift" => Some(Key::Shift),
        "Meta" | "Super" => Some(Key::Meta),
        "ArrowUp" => Some(Key::UpArrow),
        "ArrowDown" => Some(Key::DownArrow),
        "ArrowLeft" => Some(Key::LeftArrow),
        "ArrowRight" => Some(Key::RightArrow),
        "Delete" => Some(Key::Delete),
        "Home" => Some(Key::Home),
        "End" => Some(Key::End),
        "PageUp" => Some(Key::PageUp),
        "PageDown" => Some(Key::PageDown),
        "CapsLock" => Some(Key::CapsLock),
        other => {
            let mut chars = other.chars();
            match (chars.next(), chars.next()) {
                (Some(ch), None) => Some(Key::Unicode(ch)),
                _ => None,
            }
        }
    }
}
