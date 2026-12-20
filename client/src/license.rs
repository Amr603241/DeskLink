use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use ring::signature::{UnparsedPublicKey, ED25519};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

/// Ed25519 public key (32 bytes) embedded in the client.
/// The corresponding private PKCS#8 key lives ONLY in the vendor `keygen` tool.
pub const ED25519_PUBLIC_KEY: [u8; 32] = [
    129, 250, 241, 37, 90, 109, 23, 45, 60, 30, 151, 16, 75, 25, 138, 24,
    214, 58, 44, 105, 129, 248, 26, 82, 123, 232, 24, 191, 103, 86, 94, 133,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LicenseTier {
    Free,
    Pro,
    Enterprise,
}

impl LicenseTier {
    pub fn display_name(self) -> &'static str {
        match self {
            LicenseTier::Free => "DeskLink Community / Free",
            LicenseTier::Pro => "DeskLink Pro",
            LicenseTier::Enterprise => "DeskLink Enterprise",
        }
    }

    #[allow(dead_code)]
    pub fn short_badge(self) -> &'static str {
        match self {
            LicenseTier::Free => "",
            LicenseTier::Pro => "PRO",
            LicenseTier::Enterprise => "ENT",
        }
    }

    pub fn entitlements(self) -> LicenseEntitlements {
        match self {
            LicenseTier::Free => LicenseEntitlements {
                max_concurrent_sessions: 1,
                high_quality_video: false,
                remote_audio: true,
                session_recording: false,
                whiteboard: false,
                wake_on_lan: false,
                access_control_list: false,
                privacy_mode: false,
                remote_printing: false,
            },
            LicenseTier::Pro => LicenseEntitlements {
                max_concurrent_sessions: 5,
                high_quality_video: true,
                remote_audio: true,
                session_recording: true,
                whiteboard: true,
                wake_on_lan: true,
                access_control_list: false,
                privacy_mode: false,
                remote_printing: false,
            },
            LicenseTier::Enterprise => LicenseEntitlements {
                max_concurrent_sessions: 99,
                high_quality_video: true,
                remote_audio: true,
                session_recording: true,
                whiteboard: true,
                wake_on_lan: true,
                access_control_list: true,
                privacy_mode: true,
                remote_printing: true,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LicenseEntitlements {
    pub max_concurrent_sessions: usize,
    pub high_quality_video: bool,
    pub remote_audio: bool,
    pub session_recording: bool,
    pub whiteboard: bool,
    pub wake_on_lan: bool,
    pub access_control_list: bool,
    pub privacy_mode: bool,
    pub remote_printing: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LicensePayload {
    pub id: String,
    pub holder: String,
    pub tier: LicenseTier,
    /// `0` means Lifetime; otherwise `YYYYMMDD`.
    pub expires_yyyymmdd: u32,
    pub max_devices: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_sessions: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hardware_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LicenseInfo {
    pub id: String,
    pub holder: String,
    pub tier: LicenseTier,
    pub expires_yyyymmdd: u32,
    pub max_devices: u32,
    pub max_sessions: u32,
    pub hardware_id: Option<String>,
}

impl LicenseInfo {
    pub fn formatted_expiry(&self) -> String {
        if self.expires_yyyymmdd == 0 {
            return "مدى الحياة".to_string();
        }
        let y = self.expires_yyyymmdd / 10000;
        let m = (self.expires_yyyymmdd / 100) % 100;
        let d = self.expires_yyyymmdd % 100;
        format!("{y:04}-{m:02}-{d:02}")
    }

    pub fn days_remaining(&self, today_yyyymmdd: u32) -> Option<i64> {
        if self.expires_yyyymmdd == 0 {
            return None;
        }
        let exp_days = yyyymmdd_to_days(self.expires_yyyymmdd)?;
        let today_days = yyyymmdd_to_days(today_yyyymmdd)?;
        Some(exp_days - today_days)
    }

    #[allow(dead_code)]
    pub fn entitlements(&self) -> LicenseEntitlements {
        self.tier.entitlements()
    }
}

/// Computes a stable hardware fingerprint (`HW-XXXXXXXXXXXX`) for this Windows machine.
pub fn hardware_fingerprint() -> &'static str {
    static FINGERPRINT: OnceLock<String> = OnceLock::new();
    FINGERPRINT.get_or_init(|| {
        let mut hasher = Sha256::new();
        hasher.update(b"desklink-hw-v1:");

        if let Some(guid) = read_windows_machine_guid() {
            hasher.update(guid.as_bytes());
        } else {
            let computer = std::env::var("COMPUTERNAME").unwrap_or_default();
            let user = std::env::var("USERNAME").unwrap_or_default();
            let arch = std::env::var("PROCESSOR_IDENTIFIER").unwrap_or_default();
            hasher.update(computer.as_bytes());
            hasher.update(b"|");
            hasher.update(user.as_bytes());
            hasher.update(b"|");
            hasher.update(arch.as_bytes());
        }

        let digest = hasher.finalize();
        format!("HW-{}", hex::encode_upper(&digest[..6]))
    })
}

#[cfg(target_os = "windows")]
fn read_windows_machine_guid() -> Option<String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    let out = std::process::Command::new("reg")
        .args([
            "query",
            r"HKLM\SOFTWARE\Microsoft\Cryptography",
            "/v",
            "MachineGuid",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        if line.contains("MachineGuid") {
            if let Some(val) = line.split_whitespace().last() {
                let trimmed = val.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
        }
    }
    None
}

#[cfg(not(target_os = "windows"))]
fn read_windows_machine_guid() -> Option<String> {
    None
}

/// Verifies an Ed25519-signed `DSK2.<PAYLOAD>.<SIG>` license key against
/// the embedded public key, current date, and optional hardware fingerprint.
pub fn verify_license_key(raw: &str, today_yyyymmdd: u32) -> Result<LicenseInfo, String> {
    verify_license_key_for_hw(raw, today_yyyymmdd, hardware_fingerprint())
}

pub fn verify_license_key_for_hw(
    raw: &str,
    today_yyyymmdd: u32,
    current_hw: &str,
) -> Result<LicenseInfo, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("لم يتم إدخال مفتاح ترخيص".into());
    }

    let parts: Vec<&str> = trimmed.split('.').collect();
    if parts.len() != 3 || parts[0] != "DSK2" {
        return Err("صيغة المفتاح غير صالحة (المتوقع: DSK2.<PAYLOAD>.<SIGNATURE>)".into());
    }

    let payload_b64 = parts[1];
    let sig_b64 = parts[2];

    let sig_bytes = URL_SAFE_NO_PAD
        .decode(sig_b64)
        .map_err(|_| "توقيع مفتاح الترخيص تالف (Base64 غير صالح)".to_string())?;

    let signed_msg = format!("DSK2.{payload_b64}");
    let public_key = UnparsedPublicKey::new(&ED25519, &ED25519_PUBLIC_KEY);
    public_key
        .verify(signed_msg.as_bytes(), &sig_bytes)
        .map_err(|_| "توقيع مفتاح الترخيص غير صحيح (مفتاح مزوّر أو غير معتمد)".to_string())?;

    let payload_bytes = URL_SAFE_NO_PAD
        .decode(payload_b64)
        .map_err(|_| "بيانات الترخيص تالفة".to_string())?;
    let payload: LicensePayload = serde_json::from_slice(&payload_bytes)
        .map_err(|_| "تعذر قراءة بيانات الترخيص".to_string())?;

    if payload.tier == LicenseTier::Free {
        return Err("هذا المفتاح مخصص للنسخة المجانية فقط".into());
    }

    if payload.expires_yyyymmdd != 0 && payload.expires_yyyymmdd < today_yyyymmdd {
        let y = payload.expires_yyyymmdd / 10000;
        let m = (payload.expires_yyyymmdd / 100) % 100;
        let d = payload.expires_yyyymmdd % 100;
        return Err(format!("انتهت صلاحية مفتاح الترخيص في {y:04}-{m:02}-{d:02}"));
    }

    if let Some(ref bound_hw) = payload.hardware_id {
        if !bound_hw.eq_ignore_ascii_case(current_hw) {
            return Err(format!(
                "هذا المفتاح مرتبط بجهاز آخر ({bound_hw}) ولا يطابق بصمة هذا الجهاز ({current_hw})"
            ));
        }
    }

    let max_sessions = payload
        .max_sessions
        .unwrap_or_else(|| payload.tier.entitlements().max_concurrent_sessions as u32)
        .max(1);

    Ok(LicenseInfo {
        id: payload.id,
        holder: payload.holder,
        tier: payload.tier,
        expires_yyyymmdd: payload.expires_yyyymmdd,
        max_devices: payload.max_devices,
        max_sessions,
        hardware_id: payload.hardware_id,
    })
}

/// Returns the allowed concurrent remote sessions for the given license key (Free = 1).
pub fn active_max_sessions(license_key: &str, today_yyyymmdd: u32) -> usize {
    match verify_license_key(license_key, today_yyyymmdd) {
        Ok(info) => info.max_sessions.max(1) as usize,
        Err(_) => LicenseTier::Free.entitlements().max_concurrent_sessions,
    }
}

fn yyyymmdd_to_days(yyyymmdd: u32) -> Option<i64> {
    let y = (yyyymmdd / 10000) as i64;
    let m = ((yyyymmdd / 100) % 100) as i64;
    let d = (yyyymmdd % 100) as i64;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let y = y - if m <= 2 { 1 } else { 0 };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

/// Returns approximate current UTC date as `YYYYMMDD`.
pub fn current_yyyymmdd() -> u32 {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u32;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = (y + if m <= 2 { 1 } else { 0 }) as u32;
    year * 10000 + m * 100 + d
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::Ed25519KeyPair;

    const TEST_PKCS8: &[u8] = &[
        48, 81, 2, 1, 1, 48, 5, 6, 3, 43, 101, 112, 4, 34, 4, 32, 166, 241, 21, 199,
        229, 115, 206, 226, 33, 137, 215, 22, 41, 136, 31, 12, 6, 125, 250, 243, 40,
        239, 66, 5, 123, 99, 168, 47, 173, 248, 161, 29, 129, 33, 0, 129, 250, 241,
        37, 90, 109, 23, 45, 60, 30, 151, 16, 75, 25, 138, 24, 214, 58, 44, 105, 129,
        248, 26, 82, 123, 232, 24, 191, 103, 86, 94, 133,
    ];

    fn sign_for_test(pkcs8: &[u8], payload: &LicensePayload) -> String {
        let kp = Ed25519KeyPair::from_pkcs8(pkcs8).unwrap();
        let json = serde_json::to_vec(payload).unwrap();
        let payload_b64 = URL_SAFE_NO_PAD.encode(&json);
        let msg = format!("DSK2.{payload_b64}");
        let sig = kp.sign(msg.as_bytes());
        let sig_b64 = URL_SAFE_NO_PAD.encode(sig.as_ref());
        format!("DSK2.{payload_b64}.{sig_b64}")
    }

    #[test]
    fn valid_pro_and_enterprise_keys_verify() {
        let pro_key = sign_for_test(
            TEST_PKCS8,
            &LicensePayload {
                id: "LIC-PRO-001".into(),
                holder: "Amr".into(),
                tier: LicenseTier::Pro,
                expires_yyyymmdd: 20281231,
                max_devices: 5,
                max_sessions: Some(8),
                hardware_id: None,
            },
        );
        let info = verify_license_key_for_hw(&pro_key, 20261219, "HW-ANY").unwrap();
        assert_eq!(info.tier, LicenseTier::Pro);
        assert_eq!(info.holder, "Amr");
        assert_eq!(info.expires_yyyymmdd, 20281231);
        assert_eq!(info.max_sessions, 8);
        assert!(info.days_remaining(20261219).unwrap() > 700);

        let ent_key = sign_for_test(
            TEST_PKCS8,
            &LicensePayload {
                id: "LIC-ENT-002".into(),
                holder: "Enterprise".into(),
                tier: LicenseTier::Enterprise,
                expires_yyyymmdd: 0,
                max_devices: 100,
                max_sessions: None,
                hardware_id: Some("HW-112233445566".into()),
            },
        );
        let info_ent =
            verify_license_key_for_hw(&ent_key, 20261219, "HW-112233445566").unwrap();
        assert_eq!(info_ent.tier, LicenseTier::Enterprise);
        assert_eq!(info_ent.max_sessions, 99);
        assert_eq!(info_ent.formatted_expiry(), "مدى الحياة");
        assert!(verify_license_key_for_hw(&ent_key, 20261219, "HW-OTHER").is_err());
    }

    #[test]
    fn forged_or_expired_keys_are_rejected() {
        let forged = sign_for_test(
            TEST_PKCS8,
            &LicensePayload {
                id: "LIC-1".into(),
                holder: "Test".into(),
                tier: LicenseTier::Pro,
                expires_yyyymmdd: 20281231,
                max_devices: 5,
                max_sessions: None,
                hardware_id: None,
            },
        );
        let mut forged_bytes = forged.into_bytes();
        let idx = forged_bytes.len() - 5;
        forged_bytes[idx] = if forged_bytes[idx] == b'A' { b'B' } else { b'A' };
        let forged = String::from_utf8(forged_bytes).unwrap();
        assert!(verify_license_key_for_hw(&forged, 20261219, "HW-ANY").is_err());

        let expired = sign_for_test(
            TEST_PKCS8,
            &LicensePayload {
                id: "LIC-2".into(),
                holder: "Test".into(),
                tier: LicenseTier::Pro,
                expires_yyyymmdd: 20200101,
                max_devices: 5,
                max_sessions: Some(10),
                hardware_id: None,
            },
        );
        assert!(verify_license_key_for_hw(&expired, 20261219, "HW-ANY").is_err());
        assert_eq!(active_max_sessions(&expired, 20261219), 1);
        assert_eq!(active_max_sessions("", 20261219), 1);
        assert!(verify_license_key("INVALID-KEY", 20261219).is_err());
        assert!(verify_license_key("DSK2.abc.def", 20261219).is_err());
    }
}
