use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MountState {
    #[default]
    Disconnected,
    Connecting,
    Mounted,
    UnmountingOffline,
    Reconnecting,
    AuthFailed,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub device_id: String,
    pub device_name: String,
    pub control_port: u16,
    pub autostart: bool,
    pub minimize_to_tray: bool,
    #[serde(default = "default_true")]
    pub auto_check_updates: bool,
    pub theme: ThemeMode,
    pub language: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            device_id: String::new(),
            device_name: "MoMount-PC".to_string(),
            control_port: 45821,
            autostart: false,
            minimize_to_tray: true,
            auto_check_updates: true,
            theme: ThemeMode::System,
            language: "zh-CN".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalShareConfig {
    pub share_id: String,
    pub name: String,
    pub path: String,
    pub password_dpapi: String,
    pub read_only: bool,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedMountConfig {
    pub mount_id: String,
    pub device_id: String,
    pub device_name: String,
    pub share_id: String,
    pub share_name: String,
    pub last_ip: String,
    pub control_port: u16,
    pub drive_letter: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mount_path: Option<String>,
    pub password_dpapi: Option<String>,
    pub auto_mount: bool,
    pub is_manual: bool,
    pub read_only: bool,
}

impl SavedMountConfig {
    pub fn effective_mount_target(&self) -> &str {
        if cfg!(target_os = "macos") {
            self.mount_path.as_deref().unwrap_or_default()
        } else {
            &self.drive_letter
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManualPeerConfig {
    pub device_id: Option<String>,
    pub host: String,
    pub control_port: u16,
    pub label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedConfig {
    pub settings: AppSettings,
    #[serde(default)]
    pub shares: Vec<LocalShareConfig>,
    #[serde(default)]
    pub mounts: Vec<SavedMountConfig>,
    #[serde(default)]
    pub manual_peers: Vec<ManualPeerConfig>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalShareView {
    pub share_id: String,
    pub name: String,
    pub path: String,
    pub read_only: bool,
    pub enabled: bool,
    pub running: bool,
    pub sftp_port: Option<u16>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteShareView {
    pub share_id: String,
    pub name: String,
    pub read_only: bool,
    pub sftp_port: u16,
    pub online: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerView {
    pub device_id: String,
    pub device_name: String,
    pub ip: String,
    pub control_port: u16,
    pub online: bool,
    pub is_manual: bool,
    pub last_seen_ms: i64,
    pub shares: Vec<RemoteShareView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MountStatusView {
    pub mount_id: String,
    pub device_id: String,
    pub device_name: String,
    pub share_id: String,
    pub share_name: String,
    pub ip: String,
    pub control_port: u16,
    pub drive_letter: String,
    #[serde(default)]
    pub mount_path: Option<String>,
    pub state: MountState,
    pub auto_mount: bool,
    pub is_manual: bool,
    pub has_saved_password: bool,
    pub read_only: bool,
    pub speed_bytes_per_sec: u64,
    pub error: Option<String>,
}

impl MountStatusView {
    pub fn effective_mount_target(&self) -> &str {
        if cfg!(target_os = "macos") {
            self.mount_path.as_deref().unwrap_or_default()
        } else {
            &self.drive_letter
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalDriveInfo {
    pub letter: String,
    pub path: String,
    pub label: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub drive_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemStatus {
    pub platform: String,
    pub mount_backend: String,
    pub default_mounts_root: Option<String>,
    pub app_version: String,
    pub winfsp_installed: bool,
    pub winfsp_version: Option<String>,
    pub rclone_available: bool,
    pub rclone_version: Option<String>,
    pub vfs_cache_bytes: u64,
    pub local_ips: Vec<String>,
    pub control_port: u16,
    pub firewall_rule_hint: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppStateSnapshot {
    pub settings: AppSettings,
    pub system_status: SystemStatus,
    pub local_shares: Vec<LocalShareView>,
    pub peers: Vec<PeerView>,
    pub mounts: Vec<MountStatusView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WinFspInstallProgress {
    pub stage: String,
    pub progress: u8,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddShareInput {
    pub name: String,
    pub path: String,
    pub password: String,
    pub read_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateShareInput {
    pub share_id: String,
    pub name: String,
    pub password: Option<String>,
    pub read_only: bool,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MountShareInput {
    pub device_id: String,
    pub device_name: String,
    pub share_id: String,
    pub share_name: String,
    pub ip: String,
    pub control_port: u16,
    pub drive_letter: String,
    #[serde(default)]
    pub mount_path: Option<String>,
    pub password: String,
    pub remember_password: bool,
    pub auto_mount: bool,
    pub is_manual: bool,
    pub read_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateSettingsInput {
    pub device_name: Option<String>,
    pub autostart: Option<bool>,
    pub minimize_to_tray: Option<bool>,
    pub auto_check_updates: Option<bool>,
    pub theme: Option<ThemeMode>,
    pub language: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckResult {
    pub has_update: bool,
    pub current_version: String,
    pub latest_version: String,
    pub release_name: String,
    pub release_notes: String,
    pub published_at: Option<String>,
    pub release_url: String,
    pub asset_name: Option<String>,
    pub asset_size: Option<u64>,
    pub download_url: Option<String>,
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProgress {
    pub stage: String,
    pub percent: u8,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveryBeacon {
    pub v: u8,
    pub device_id: String,
    pub device_name: String,
    pub control_port: u16,
    pub share_count: usize,
    pub ts: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerInfoResponse {
    pub device_id: String,
    pub device_name: String,
    pub app_version: String,
    pub shares: Vec<RemoteShareView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChallengeResponse {
    pub nonce: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyRequest {
    pub nonce: String,
    pub hmac_hex: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyResponse {
    pub ok: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PingResponse {
    pub ok: bool,
    pub device_id: String,
}
