/// RAII guard that hides the Windows desktop wallpaper during a Host session
/// and restores the original wallpaper path automatically when dropped.
pub struct WallpaperGuard {
    original_path: Option<Vec<u16>>,
}

#[cfg(target_os = "windows")]
mod win32 {
    use std::ffi::c_void;

    pub const SPI_GETDESKWALLPAPER: u32 = 0x0073;
    pub const SPI_SETDESKWALLPAPER: u32 = 0x0014;
    pub const SPIF_SENDCHANGE: u32 = 0x0002;

    #[link(name = "user32")]
    extern "system" {
        pub fn SystemParametersInfoW(
            uiAction: u32,
            uiParam: u32,
            pvParam: *mut c_void,
            fWinIni: u32,
        ) -> i32;
    }
}

impl WallpaperGuard {
    pub fn hide() -> Self {
        #[cfg(target_os = "windows")]
        {
            use std::ffi::c_void;
            let mut buf = vec![0u16; 512];
            // SAFETY: `buf` is a writable 512-element UTF-16 buffer for `SPI_GETDESKWALLPAPER`.
            let ok = unsafe {
                win32::SystemParametersInfoW(
                    win32::SPI_GETDESKWALLPAPER,
                    buf.len() as u32,
                    buf.as_mut_ptr() as *mut c_void,
                    0,
                )
            };
            if ok != 0 {
                let mut empty: [u16; 1] = [0];
                // SAFETY: `empty` is a valid NUL-terminated empty UTF-16 string.
                unsafe {
                    win32::SystemParametersInfoW(
                        win32::SPI_SETDESKWALLPAPER,
                        0,
                        empty.as_mut_ptr() as *mut c_void,
                        win32::SPIF_SENDCHANGE,
                    );
                }
                return Self {
                    original_path: Some(buf),
                };
            }
        }
        Self {
            original_path: None,
        }
    }
}

impl Drop for WallpaperGuard {
    fn drop(&mut self) {
        #[cfg(target_os = "windows")]
        if let Some(mut orig) = self.original_path.take() {
            use std::ffi::c_void;
            // SAFETY: `orig` holds the NUL-terminated UTF-16 path captured by `SPI_GETDESKWALLPAPER`.
            unsafe {
                win32::SystemParametersInfoW(
                    win32::SPI_SETDESKWALLPAPER,
                    0,
                    orig.as_mut_ptr() as *mut c_void,
                    win32::SPIF_SENDCHANGE,
                );
            }
        }
    }
}
