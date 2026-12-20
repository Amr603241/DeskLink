use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

/// RAII guard for the host Privacy Screen.
///
/// On Windows, covers the entire virtual desktop with a black topmost window and
/// blocks local keyboard/mouse input via `BlockInput(TRUE)`. Automatically restores
/// input and destroys the overlay on `Drop` or if the local user presses `Esc`
/// (or `Ctrl+Alt+Del`, which Windows handles natively to unblock `BlockInput`).
pub struct PrivacyScreenGuard {
    active: Arc<AtomicBool>,
}

impl PrivacyScreenGuard {
    pub fn activate() -> Self {
        let active = Arc::new(AtomicBool::new(true));
        #[cfg(target_os = "windows")]
        {
            let flag = Arc::clone(&active);
            thread::spawn(move || {
                run_windows_privacy_window(flag);
            });
        }
        Self { active }
    }

    #[allow(dead_code)]
    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }
}

impl Drop for PrivacyScreenGuard {
    fn drop(&mut self) {
        self.active.store(false, Ordering::Release);
        #[cfg(target_os = "windows")]
        unsafe {
            // SAFETY: Unblocking local input on Drop guarantees the host user is never
            // stranded even if the session disconnects unexpectedly or panics.
            let _ = BlockInput(0);
        }
    }
}

#[cfg(target_os = "windows")]
#[link(name = "user32")]
extern "system" {
    fn BlockInput(f_block_it: i32) -> i32;
    fn GetAsyncKeyState(v_key: i32) -> i16;
    fn GetSystemMetrics(n_index: i32) -> i32;
    fn CreateWindowExW(
        dw_ex_style: u32,
        lp_class_name: *const u16,
        lp_window_name: *const u16,
        dw_style: u32,
        x: i32,
        y: i32,
        n_width: i32,
        n_height: i32,
        h_wnd_parent: isize,
        h_menu: isize,
        h_instance: isize,
        lp_param: isize,
    ) -> isize;
    fn ShowWindow(h_wnd: isize, n_cmd_show: i32) -> i32;
    fn DestroyWindow(h_wnd: isize) -> i32;
    fn PeekMessageW(
        lp_msg: *mut [u8; 48],
        h_wnd: isize,
        w_msg_filter_min: u32,
        w_msg_filter_max: u32,
        w_remove_msg: u32,
    ) -> i32;
    fn TranslateMessage(lp_msg: *const [u8; 48]) -> i32;
    fn DispatchMessageW(lp_msg: *const [u8; 48]) -> isize;
}

#[cfg(target_os = "windows")]
fn run_windows_privacy_window(active: Arc<AtomicBool>) {
    const SM_XVIRTUALSCREEN: i32 = 76;
    const SM_YVIRTUALSCREEN: i32 = 77;
    const SM_CXVIRTUALSCREEN: i32 = 78;
    const SM_CYVIRTUALSCREEN: i32 = 79;
    const WS_POPUP: u32 = 0x8000_0000;
    const WS_VISIBLE: u32 = 0x1000_0000;
    const WS_EX_TOPMOST: u32 = 0x0000_0008;
    const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
    const SW_SHOW: i32 = 5;
    const PM_REMOVE: u32 = 1;
    const VK_ESCAPE: i32 = 0x1B;

    // Built-in "Static" class UTF-16 null-terminated
    let class_name: Vec<u16> = "Static\0".encode_utf16().collect();
    let title: Vec<u16> = "DeskLink Privacy\0".encode_utf16().collect();

    let hwnd = unsafe {
        // SAFETY: Read virtual desktop dimensions and create a standard topmost Static popup window.
        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1920);
        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1080);
        let h = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_POPUP | WS_VISIBLE,
            vx,
            vy,
            vw,
            vh,
            0,
            0,
            0,
            0,
        );
        if h != 0 {
            let _ = ShowWindow(h, SW_SHOW);
        }
        // SAFETY: Temporarily block local input while Privacy Screen is active; released on Esc or Drop.
        let _ = BlockInput(1);
        h
    };

    let mut msg = [0u8; 48];
    while active.load(Ordering::Acquire) {
        unsafe {
            // SAFETY: Pump Win32 messages for our owned window and poll emergency local Esc key.
            while PeekMessageW(&mut msg, hwnd, 0, 0, PM_REMOVE) != 0 {
                let _ = TranslateMessage(&msg);
                let _ = DispatchMessageW(&msg);
            }
            if (GetAsyncKeyState(VK_ESCAPE) as u16 & 0x8000) != 0 {
                active.store(false, Ordering::Release);
                break;
            }
        }
        thread::sleep(Duration::from_millis(25));
    }

    unsafe {
        // SAFETY: Always unblock local input and destroy our owned overlay window on exit.
        let _ = BlockInput(0);
        if hwnd != 0 {
            let _ = DestroyWindow(hwnd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn privacy_screen_guard_restores_on_drop() {
        let guard = PrivacyScreenGuard {
            active: Arc::new(AtomicBool::new(true)),
        };
        assert!(guard.is_active());
        let flag = Arc::clone(&guard.active);
        drop(guard);
        assert!(!flag.load(Ordering::Acquire));
    }
}
