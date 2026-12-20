use serde::Deserialize;
use std::process::Command;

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
}

#[derive(Debug, Deserialize)]
struct GithubReleaseJson {
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    html_url: String,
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
        Some(UpdateInfo {
            latest_version: parsed.tag_name,
            download_url: url,
        })
    } else {
        None
    }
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
