use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::Context;
use uuid::Uuid;

use crate::models::{AppSettings, PersistedConfig, ThemeMode};

const DEFAULT_CONTROL_PORT: u16 = 45821;

/// Returns `%APPDATA%\MoMount`, creating it if missing.
pub fn app_data_dir() -> PathBuf {
    let base = dirs::config_dir()
        .or_else(|| std::env::var_os("APPDATA").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("MoMount");
    if let Err(err) = std::fs::create_dir_all(&dir) {
        tracing::warn!("failed to create app data dir {}: {err}", dir.display());
    }
    dir
}

/// Returns `%LOCALAPPDATA%\MoMount\vfs-cache`, creating it if missing.
pub fn vfs_cache_root() -> PathBuf {
    let base = dirs::data_local_dir()
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from))
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join("MoMount").join("vfs-cache");
    if let Err(err) = std::fs::create_dir_all(&dir) {
        tracing::warn!("failed to create vfs cache root {}: {err}", dir.display());
    }
    dir
}

/// Returns the default path to `config.json` inside `app_data_dir()`.
pub fn config_file_path() -> PathBuf {
    app_data_dir().join("config.json")
}

/// Builds a fresh default configuration for first-run initialization.
pub fn default_config() -> PersistedConfig {
    let device_name = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "MoMount-PC".to_string());

    PersistedConfig {
        settings: AppSettings {
            device_id: Uuid::new_v4().to_string(),
            device_name,
            control_port: DEFAULT_CONTROL_PORT,
            autostart: false,
            minimize_to_tray: true,
            auto_check_updates: true,
            theme: ThemeMode::System,
            language: "zh-CN".to_string(),
        },
        shares: Vec::new(),
        mounts: Vec::new(),
        manual_peers: Vec::new(),
    }
}

/// Loads persisted configuration from `%APPDATA%\MoMount\config.json`, creating defaults on first run.
pub fn load_config() -> anyhow::Result<PersistedConfig> {
    load_config_from(&config_file_path())
}

/// Loads persisted configuration from an explicit path, creating defaults if missing.
pub fn load_config_from(path: &Path) -> anyhow::Result<PersistedConfig> {
    if !path.exists() {
        let cfg = default_config();
        save_config_to(path, &cfg)?;
        return Ok(cfg);
    }

    let raw = std::fs::read_to_string(path)
        .with_context(|| format!("failed to read config at {}", path.display()))?;
    let mut cfg: PersistedConfig = serde_json::from_str(&raw)
        .with_context(|| format!("failed to parse config JSON at {}", path.display()))?;

    let mut dirty = false;
    if cfg.settings.device_id.trim().is_empty() {
        cfg.settings.device_id = Uuid::new_v4().to_string();
        dirty = true;
    }
    if cfg.settings.control_port == 0 {
        cfg.settings.control_port = DEFAULT_CONTROL_PORT;
        dirty = true;
    }
    if cfg.settings.language.trim().is_empty() {
        cfg.settings.language = "zh-CN".to_string();
        dirty = true;
    }
    if dirty {
        save_config_to(path, &cfg)?;
    }

    Ok(cfg)
}

/// Atomically persists configuration to `%APPDATA%\MoMount\config.json`.
pub fn save_config(cfg: &PersistedConfig) -> anyhow::Result<()> {
    save_config_to(&config_file_path(), cfg)
}

/// Atomically writes configuration to `path` via a `.tmp` sibling file followed by rename.
pub fn save_config_to(path: &Path, cfg: &PersistedConfig) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("failed to create config parent dir {}", parent.display()))?;
    }

    let mut tmp_os = path.as_os_str().to_os_string();
    tmp_os.push(".tmp");
    let tmp_path = PathBuf::from(tmp_os);

    let json = serde_json::to_string_pretty(cfg).context("failed to serialize config")?;

    {
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&tmp_path)
            .with_context(|| format!("failed to open temp config {}", tmp_path.display()))?;
        file.write_all(json.as_bytes())
            .with_context(|| format!("failed to write temp config {}", tmp_path.display()))?;
        file.sync_all()
            .with_context(|| format!("failed to flush temp config {}", tmp_path.display()))?;
    }

    if let Err(err) = std::fs::rename(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err).with_context(|| {
            format!(
                "failed to atomically replace {} from {}",
                path.display(),
                tmp_path.display()
            )
        });
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{LocalShareConfig, ManualPeerConfig, SavedMountConfig};

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(prefix: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("{prefix}_{}", Uuid::new_v4()));
            std::fs::create_dir_all(&dir).expect("create temp test dir");
            Self(dir)
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn first_run_creates_valid_defaults_and_atomic_roundtrip() {
        let temp = TempDirGuard::new("momount_cfg_test");
        let cfg_path = temp.0.join("config.json");
        assert!(!cfg_path.exists());

        let initial = load_config_from(&cfg_path).expect("load_config_from first run");
        assert!(cfg_path.exists(), "first run should persist config.json");
        assert!(!initial.settings.device_id.is_empty());
        assert!(Uuid::parse_str(&initial.settings.device_id).is_ok());
        assert!(!initial.settings.device_name.is_empty());
        assert_eq!(initial.settings.control_port, 45821);
        assert!(initial.settings.minimize_to_tray);
        assert!(!initial.settings.autostart);
        assert!(matches!(initial.settings.theme, ThemeMode::System));
        assert_eq!(initial.settings.language, "zh-CN");

        let mut updated = initial.clone();
        updated.settings.device_name = "Studio-Desktop".to_string();
        updated.settings.theme = ThemeMode::Dark;
        updated.shares.push(LocalShareConfig {
            share_id: "share-1".to_string(),
            name: "Media".to_string(),
            path: "D:/Media".to_string(),
            password_dpapi: "encrypted-blob".to_string(),
            read_only: true,
            enabled: true,
        });
        updated.mounts.push(SavedMountConfig {
            mount_id: "mount-1".to_string(),
            device_id: "peer-1".to_string(),
            device_name: "NAS".to_string(),
            share_id: "share-1".to_string(),
            share_name: "Movies".to_string(),
            last_ip: "192.168.1.50".to_string(),
            control_port: 45821,
            drive_letter: "Z".to_string(),
            password_dpapi: Some("dpapi-val".to_string()),
            auto_mount: true,
            is_manual: false,
            read_only: false,
        });
        updated.manual_peers.push(ManualPeerConfig {
            device_id: Some("peer-manual".to_string()),
            host: "100.64.0.10".to_string(),
            control_port: 45821,
            label: Some("Tailscale".to_string()),
        });

        save_config_to(&cfg_path, &updated).expect("save_config_to");

        let tmp_path = PathBuf::from(format!("{}.tmp", cfg_path.display()));
        assert!(!tmp_path.exists(), "temp file must be renamed away");

        let reloaded = load_config_from(&cfg_path).expect("reload config");
        assert_eq!(reloaded.settings.device_id, updated.settings.device_id);
        assert_eq!(reloaded.settings.device_name, "Studio-Desktop");
        assert!(matches!(reloaded.settings.theme, ThemeMode::Dark));
        assert_eq!(reloaded.shares.len(), 1);
        assert_eq!(reloaded.shares[0].name, "Media");
        assert_eq!(reloaded.mounts.len(), 1);
        assert_eq!(reloaded.mounts[0].drive_letter, "Z");
        assert_eq!(reloaded.manual_peers.len(), 1);
        assert_eq!(reloaded.manual_peers[0].host, "100.64.0.10");
    }
}
