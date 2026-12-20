use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const GITHUB_LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/Amr603241/DeskLink/releases/latest";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateInfo {
    pub latest_version: String,
    pub download_url: String,
    pub asset_url: Option<String>,
    pub asset_size: u64,
}

#[derive(Debug, Deserialize)]
struct GithubAssetJson {
    #[serde(default)]
    name: String,
    #[serde(default)]
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

#[derive(Debug, Deserialize)]
struct GithubReleaseJson {
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    assets: Vec<GithubAssetJson>,
}

/// Parses `"v1.0.1"` or `"1.0.1"` into `(major, minor, patch)`.
pub fn parse_semver_tuple(raw: &str) -> Option<(u64, u64, u64)> {
    let clean = raw.trim().trim_start_matches(['v', 'V']);
    let core = clean.split('-').next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

/// Returns `true` if `latest` is strictly newer than `current`.
pub fn is_newer_version(current: &str, latest: &str) -> bool {
    match (parse_semver_tuple(current), parse_semver_tuple(latest)) {
        (Some(c), Some(l)) => l > c,
        _ => false,
    }
}

/// Non-blocking helper (intended for background thread) that checks GitHub Releases
/// for a newer version than `current_version`.
pub fn check_github_latest_release(current_version: &str) -> Option<UpdateInfo> {
    let mut cmd = Command::new("curl");
    cmd.args([
        "-sL",
        "--max-time",
        "6",
        "-H",
        "User-Agent: DeskLink-Updater",
        GITHUB_LATEST_RELEASE_API,
    ]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let parsed: GithubReleaseJson = serde_json::from_slice(&out.stdout).ok()?;
    if parsed.tag_name.trim().is_empty() {
        return None;
    }
    if is_newer_version(current_version, &parsed.tag_name) {
        let url = if parsed.html_url.trim().is_empty() {
            "https://github.com/Amr603241/DeskLink/releases/latest".to_string()
        } else {
            parsed.html_url
        };
        let target_asset_name = if cfg!(windows) {
            "DeskLink.exe"
        } else {
            "DeskLink-linux-x64.tar.gz"
        };
        let asset = parsed
            .assets
            .into_iter()
            .find(|a| a.name.eq_ignore_ascii_case(target_asset_name));
        let (asset_url, asset_size) = match asset {
            Some(a) if !a.browser_download_url.trim().is_empty() => {
                (Some(a.browser_download_url), a.size)
            }
            _ => (None, 0),
        };
        Some(UpdateInfo {
            latest_version: parsed.tag_name,
            download_url: url,
            asset_url,
            asset_size,
        })
    } else {
        None
    }
}

/// Removes any leftover `DeskLink.exe.old` from a previous in-app self-update.
pub fn cleanup_old_exe_on_startup() {
    if let Ok(exe) = std::env::current_exe() {
        let old = exe.with_extension("exe.old");
        if old.exists() {
            let _ = std::fs::remove_file(old);
        }
    }
}

/// Downloads `asset_url` to a temporary file next to the current executable (or temp dir),
/// calling `on_progress(downloaded_bytes, total_bytes)` periodically until finished.
pub fn download_update_binary(
    asset_url: &str,
    expected_size: u64,
    mut on_progress: impl FnMut(u64, u64),
) -> Result<PathBuf, String> {
    let cur_exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let parent = cur_exe
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(std::env::temp_dir);
    let tmp_path = parent.join("DeskLink_update.tmp");
    let final_path = parent.join("DeskLink_update.exe");
    let _ = std::fs::remove_file(&tmp_path);
    let _ = std::fs::remove_file(&final_path);

    let mut cmd = Command::new("curl");
    cmd.args(["-sSL", "--fail", "--max-time", "180", "-o"])
        .arg(&tmp_path)
        .arg(asset_url);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("تعذر تشغيل curl لتنزيل التحديث: {e}"))?;

    loop {
        if let Some(status) = child
            .try_wait()
            .map_err(|e| format!("خطأ أثناء مراقبة التنزيل: {e}"))?
        {
            if !status.success() {
                let _ = std::fs::remove_file(&tmp_path);
                return Err(format!("فشل تنزيل التحديث (رمز الخروج: {:?})", status.code()));
            }
            break;
        }
        let downloaded = std::fs::metadata(&tmp_path).map(|m| m.len()).unwrap_or(0);
        on_progress(downloaded, expected_size);
        std::thread::sleep(Duration::from_millis(150));
    }

    let downloaded = std::fs::metadata(&tmp_path).map(|m| m.len()).unwrap_or(0);
    if downloaded < 1024 {
        let _ = std::fs::remove_file(&tmp_path);
        return Err("الملف المنزّل غير مكتمل أو فارغ".to_string());
    }
    on_progress(downloaded, expected_size.max(downloaded));
    std::fs::rename(&tmp_path, &final_path)
        .map_err(|e| format!("تعذر تجهيز ملف التحديث: {e}"))?;
    Ok(final_path)
}

/// Replaces the currently running executable with `new_exe` and relaunches DeskLink.
pub fn apply_self_update_and_restart(new_exe: &Path) -> Result<(), String> {
    let cur_exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let old_exe = cur_exe.with_extension("exe.old");
    let _ = std::fs::remove_file(&old_exe);

    std::fs::rename(&cur_exe, &old_exe)
        .map_err(|e| format!("تعذر استبدال الملف الحالي (تأكد من الصلاحيات): {e}"))?;
    if let Err(err) = std::fs::rename(new_exe, &cur_exe) {
        let _ = std::fs::rename(&old_exe, &cur_exe);
        return Err(format!("تعذر نقل التحديث الجديد: {err}"));
    }

    Command::new(&cur_exe)
        .spawn()
        .map_err(|e| format!("تعذر إعادة تشغيل التطبيق: {e}"))?;
    std::process::exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_comparison_detects_newer_releases() {
        assert!(is_newer_version("0.1.0", "v1.0.1"));
        assert!(is_newer_version("v1.0.0", "v1.0.1"));
        assert!(is_newer_version("1.0.1", "v1.1.0"));
        assert!(!is_newer_version("1.0.1", "v1.0.1"));
        assert!(!is_newer_version("1.2.0", "v1.0.9"));
        assert_eq!(parse_semver_tuple("v2.3.4"), Some((2, 3, 4)));
    }
}
