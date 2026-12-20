use common::{SystemProcessInfo, SystemStats};
use std::sync::Mutex;

static PREV_CPU_TIMES: Mutex<Option<(u64, u64, u64)>> = Mutex::new(None);

/// Collects CPU usage, RAM usage, hostname, and top running processes (sorted by memory).
pub fn collect_system_stats() -> SystemStats {
    let hostname = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "Remote-PC".into());

    let cpu_cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);

    #[cfg(target_os = "windows")]
    {
        let os_name = "Windows".to_string();
        let cpu_name = std::env::var("PROCESSOR_IDENTIFIER")
            .unwrap_or_else(|_| format!("x64 ({cpu_cores} Cores)"));
        let cpu_usage_percent = win_sys::sample_cpu_percent();
        let (ram_used_mb, ram_total_mb) = win_sys::memory_usage_mb();
        let disk_c_free_gb = win_sys::disk_c_free_gb();
        let processes = win_sys::list_processes();
        SystemStats {
            hostname,
            os_name,
            cpu_name,
            cpu_cores,
            cpu_usage_percent,
            ram_used_mb,
            ram_total_mb,
            disk_c_free_gb,
            processes,
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        SystemStats {
            hostname,
            os_name: std::env::consts::OS.to_string(),
            cpu_name: format!("CPU ({cpu_cores} Cores)"),
            cpu_cores,
            cpu_usage_percent: 0.0,
            ram_used_mb: 0,
            ram_total_mb: 0,
            disk_c_free_gb: None,
            processes: Vec::new(),
        }
    }
}

/// Terminates a running process by PID (with safety guards for critical system/self PIDs).
pub fn kill_process(pid: u32) -> (bool, String) {
    if pid == 0 || pid == 4 {
        return (false, "لا يمكن إنهاء عملية نظام حرجة".into());
    }
    if pid == std::process::id() {
        return (false, "لا يمكن إنهاء تطبيق DeskLink نفسه من هنا".into());
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        match std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/F"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
        {
            Ok(out) if out.status.success() => {
                (true, format!("تم إنهاء العملية (PID: {pid}) بنجاح"))
            }
            Ok(out) => {
                let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                let msg = if err.is_empty() {
                    format!("فشل إنهاء العملية (PID: {pid})")
                } else {
                    format!("فشل إنهاء العملية ({pid}): {err}")
                };
                (false, msg)
            }
            Err(err) => (false, format!("تعذر تنفيذ taskkill: {err}")),
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = pid;
        (false, "غير مدعوم على هذا النظام".into())
    }
}

pub fn parse_tasklist_csv_line(line: &str) -> Option<SystemProcessInfo> {
    let trimmed = line.trim();
    if !trimmed.starts_with('"') {
        return None;
    }
    let parts: Vec<&str> = trimmed.split("\",\"").collect();
    if parts.len() < 5 {
        return None;
    }
    let name = parts[0].trim_start_matches('"').trim().to_string();
    let pid: u32 = parts[1].trim().parse().ok()?;
    let mem_raw = parts[4].trim_end_matches('"');
    let mem_kb: u64 = mem_raw
        .chars()
        .filter(|c| c.is_ascii_digit())
        .collect::<String>()
        .parse()
        .unwrap_or(0);
    Some(SystemProcessInfo {
        pid,
        name,
        memory_mb: mem_kb / 1024,
    })
}

#[cfg(target_os = "windows")]
mod win_sys {
    use super::{parse_tasklist_csv_line, PREV_CPU_TIMES};
    use common::SystemProcessInfo;
    use std::os::windows::process::CommandExt;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct FileTime {
        low: u32,
        high: u32,
    }

    impl FileTime {
        fn as_u64(self) -> u64 {
            ((self.high as u64) << 32) | (self.low as u64)
        }
    }

    #[repr(C)]
    struct MemoryStatusEx {
        dw_length: u32,
        dw_memory_load: u32,
        ull_total_phys: u64,
        ull_avail_phys: u64,
        ull_total_page_file: u64,
        ull_avail_page_file: u64,
        ull_total_virtual: u64,
        ull_avail_virtual: u64,
        ull_avail_extended_virtual: u64,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetSystemTimes(
            lp_idle_time: *mut FileTime,
            lp_kernel_time: *mut FileTime,
            lp_user_time: *mut FileTime,
        ) -> i32;
        fn GlobalMemoryStatusEx(lp_buffer: *mut MemoryStatusEx) -> i32;
    }

    pub fn sample_cpu_percent() -> f32 {
        let mut idle = FileTime::default();
        let mut kernel = FileTime::default();
        let mut user = FileTime::default();
        // SAFETY: All three `FileTime` pointers are valid mutable stack references.
        let ok = unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) };
        if ok == 0 {
            return 0.0;
        }
        let cur = (idle.as_u64(), kernel.as_u64(), user.as_u64());
        let mut guard = PREV_CPU_TIMES.lock().unwrap_or_else(|e| e.into_inner());
        let pct = if let Some(prev) = *guard {
            let d_idle = cur.0.saturating_sub(prev.0);
            let d_kernel = cur.1.saturating_sub(prev.1);
            let d_user = cur.2.saturating_sub(prev.2);
            let total = d_kernel.saturating_add(d_user);
            if total == 0 {
                0.0
            } else {
                let busy = total.saturating_sub(d_idle);
                ((busy as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32
            }
        } else {
            // Brief initial baseline sample
            std::thread::sleep(std::time::Duration::from_millis(120));
            let mut idle2 = FileTime::default();
            let mut kernel2 = FileTime::default();
            let mut user2 = FileTime::default();
            // SAFETY: All three `FileTime` pointers are valid mutable stack references.
            if unsafe { GetSystemTimes(&mut idle2, &mut kernel2, &mut user2) } != 0 {
                let c2 = (idle2.as_u64(), kernel2.as_u64(), user2.as_u64());
                let d_idle = c2.0.saturating_sub(cur.0);
                let d_kernel = c2.1.saturating_sub(cur.1);
                let d_user = c2.2.saturating_sub(cur.2);
                let total = d_kernel.saturating_add(d_user);
                *guard = Some(c2);
                if total == 0 {
                    return 0.0;
                } else {
                    let busy = total.saturating_sub(d_idle);
                    return ((busy as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32;
                }
            }
            0.0
        };
        *guard = Some(cur);
        pct
    }

    pub fn memory_usage_mb() -> (u64, u64) {
        let mut status = MemoryStatusEx {
            dw_length: std::mem::size_of::<MemoryStatusEx>() as u32,
            dw_memory_load: 0,
            ull_total_phys: 0,
            ull_avail_phys: 0,
            ull_total_page_file: 0,
            ull_avail_page_file: 0,
            ull_total_virtual: 0,
            ull_avail_virtual: 0,
            ull_avail_extended_virtual: 0,
        };
        // SAFETY: `status` has `dw_length` initialized to `size_of::<MemoryStatusEx>()`.
        if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
            return (0, 0);
        }
        let total_mb = status.ull_total_phys / (1024 * 1024);
        let avail_mb = status.ull_avail_phys / (1024 * 1024);
        (total_mb.saturating_sub(avail_mb), total_mb)
    }

    pub fn disk_c_free_gb() -> Option<f32> {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetDiskFreeSpaceExW(
                lp_directory_name: *const u16,
                lp_free_bytes_available_to_caller: *mut u64,
                lp_total_number_of_bytes: *mut u64,
                lp_total_number_of_free_bytes: *mut u64,
            ) -> i32;
        }
        let path_utf16: [u16; 4] = [b'C' as u16, b':' as u16, b'\\' as u16, 0];
        let mut avail: u64 = 0;
        let mut total: u64 = 0;
        let mut free: u64 = 0;
        // SAFETY: `path_utf16` is NUL-terminated and all output pointers are valid stack `u64`s.
        let ok = unsafe {
            GetDiskFreeSpaceExW(path_utf16.as_ptr(), &mut avail, &mut total, &mut free)
        };
        if ok == 0 {
            None
        } else {
            Some((avail as f64 / (1024.0 * 1024.0 * 1024.0)) as f32)
        }
    }

    pub fn list_processes() -> Vec<SystemProcessInfo> {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let Ok(out) = std::process::Command::new("tasklist")
            .args(["/FO", "CSV", "/NH"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
        else {
            return Vec::new();
        };
        let stdout = String::from_utf8_lossy(&out.stdout);
        let mut list: Vec<SystemProcessInfo> = stdout
            .lines()
            .filter_map(parse_tasklist_csv_line)
            .filter(|p| p.pid > 4)
            .collect();
        list.sort_by(|a, b| b.memory_mb.cmp(&a.memory_mb));
        list.truncate(60);
        list
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_tasklist_csv_extracts_pid_and_memory() {
        let line = "\"chrome.exe\",\"12480\",\"Console\",\"1\",\"245,760 K\"";
        let info = parse_tasklist_csv_line(line).unwrap();
        assert_eq!(info.name, "chrome.exe");
        assert_eq!(info.pid, 12480);
        assert_eq!(info.memory_mb, 240);
    }
}
