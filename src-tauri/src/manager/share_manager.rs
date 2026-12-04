use std::collections::{HashMap, HashSet};
use std::net::TcpListener;
use std::path::Path;
use std::sync::{Arc, Mutex, RwLock};

use anyhow::Context;
use chrono::Utc;
use tokio::sync::Mutex as AsyncMutex;
use uuid::Uuid;

use crate::config;
use crate::crypto;
use crate::engine::{ShareEngine, ShareHandle, ShareStartParams};
use crate::models::{
    AddShareInput, DiscoveryBeacon, LocalShareConfig, LocalShareView, PersistedConfig,
    RemoteShareView, UpdateShareInput,
};
use crate::network::control_api::LocalShareLookup;
use crate::network::discovery::DiscoveryBeaconSource;
use crate::win_platform;

const SFTP_PORT_MIN: u16 = 45830;
const SFTP_PORT_MAX: u16 = 45899;

type StateChangedCallback = Arc<dyn Fn() + Send + Sync>;

struct ActiveShare {
    handle: ShareHandle,
    password: String,
}

/// Manages persisted local shares and their active `rclone serve sftp` processes.
pub struct ShareManager {
    config_store: Arc<Mutex<PersistedConfig>>,
    engine: Option<Arc<dyn ShareEngine>>,
    active: Arc<RwLock<HashMap<String, ActiveShare>>>,
    errors: Arc<RwLock<HashMap<String, String>>>,
    op_lock: AsyncMutex<()>,
    on_changed: StateChangedCallback,
}

impl ShareManager {
    pub fn new(
        config_store: Arc<Mutex<PersistedConfig>>,
        engine: Option<Arc<dyn ShareEngine>>,
        on_changed: StateChangedCallback,
    ) -> Arc<Self> {
        Arc::new(Self {
            config_store,
            engine,
            active: Arc::new(RwLock::new(HashMap::new())),
            errors: Arc::new(RwLock::new(HashMap::new())),
            op_lock: AsyncMutex::new(()),
            on_changed,
        })
    }

    /// Starts all shares marked `enabled == true` in the persisted configuration.
    pub async fn start_all_enabled(&self) {
        let _guard = self.op_lock.lock().await;
        let enabled_shares: Vec<LocalShareConfig> = {
            let cfg = self
                .config_store
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            cfg.shares.iter().filter(|s| s.enabled).cloned().collect()
        };

        for share in enabled_shares {
            if let Err(err) = self.start_share_locked(&share).await {
                tracing::warn!("failed to start local share {} ({}): {err}", share.name, share.share_id);
            }
        }
        (self.on_changed)();
    }

    /// Creates, persists, and starts a new local directory/drive share.
    pub async fn add_share(&self, input: AddShareInput) -> anyhow::Result<LocalShareView> {
        let _guard = self.op_lock.lock().await;

        let name = input.name.trim().to_string();
        anyhow::ensure!(!name.is_empty(), "请输入共享名称");

        let raw_path = input.path.trim().trim_matches('"').trim().to_string();
        anyhow::ensure!(!raw_path.is_empty(), "请选择要共享的文件夹或磁盘");

        let check_path = win_platform::normalize_share_path(&raw_path);
        anyhow::ensure!(
            Path::new(&check_path).exists(),
            "共享路径不存在: {raw_path}"
        );

        anyhow::ensure!(!input.password.is_empty(), "请设置访问密码");

        let password_dpapi = crypto::dpapi_encrypt(&input.password)
            .context("使用 Windows DPAPI 加密共享密码失败")?;

        let share_cfg = LocalShareConfig {
            share_id: Uuid::new_v4().to_string(),
            name,
            path: raw_path,
            password_dpapi,
            read_only: input.read_only,
            enabled: true,
        };

        {
            let mut cfg = self
                .config_store
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            cfg.shares.insert(0, share_cfg.clone());
            config::save_config(&cfg)?;
        }

        if let Err(err) = self.start_share_locked(&share_cfg).await {
            tracing::warn!("share created but failed to start immediately: {err}");
        }

        (self.on_changed)();
        self.view_for_id(&share_cfg.share_id)
            .context("share missing after creation")
    }

    /// Updates a local share's name, optional password, read-only mode, and enabled state.
    pub async fn update_share(&self, input: UpdateShareInput) -> anyhow::Result<LocalShareView> {
        let _guard = self.op_lock.lock().await;

        let name = input.name.trim().to_string();
        anyhow::ensure!(!name.is_empty(), "请输入共享名称");

        self.stop_share_locked(&input.share_id).await;

        let updated_cfg = {
            let mut cfg = self
                .config_store
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let item = cfg
                .shares
                .iter_mut()
                .find(|s| s.share_id == input.share_id)
                .context("未找到指定的共享条目")?;

            item.name = name;
            item.read_only = input.read_only;
            item.enabled = input.enabled;

            if let Some(ref new_pass) = input.password {
                if !new_pass.is_empty() {
                    item.password_dpapi = crypto::dpapi_encrypt(new_pass)
                        .context("使用 Windows DPAPI 加密新密码失败")?;
                }
            }

            let cloned = item.clone();
            config::save_config(&cfg)?;
            cloned
        };

        if updated_cfg.enabled {
            let _ = self.start_share_locked(&updated_cfg).await;
        } else {
            let mut errs = self
                .errors
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            errs.remove(&updated_cfg.share_id);
        }

        (self.on_changed)();
        self.view_for_id(&updated_cfg.share_id)
            .context("share missing after update")
    }

    /// Enables or disables a local share and starts/stops its SFTP server accordingly.
    pub async fn toggle_share(
        &self,
        share_id: &str,
        enabled: bool,
    ) -> anyhow::Result<LocalShareView> {
        let _guard = self.op_lock.lock().await;

        let share_cfg = {
            let mut cfg = self
                .config_store
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let item = cfg
                .shares
                .iter_mut()
                .find(|s| s.share_id == share_id)
                .context("未找到指定的共享条目")?;
            item.enabled = enabled;
            let cloned = item.clone();
            config::save_config(&cfg)?;
            cloned
        };

        if enabled {
            let is_running = {
                let guard = self
                    .active
                    .read()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                guard.get(share_id).is_some_and(|a| a.handle.is_alive())
            };
            if !is_running {
                self.stop_share_locked(share_id).await;
                let _ = self.start_share_locked(&share_cfg).await;
            }
        } else {
            self.stop_share_locked(share_id).await;
            let mut errs = self
                .errors
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            errs.remove(share_id);
        }

        (self.on_changed)();
        self.view_for_id(share_id)
            .context("share missing after toggle")
    }

    /// Stops and removes a local share from persisted configuration.
    pub async fn remove_share(&self, share_id: &str) -> anyhow::Result<()> {
        let _guard = self.op_lock.lock().await;
        self.stop_share_locked(share_id).await;

        {
            let mut errs = self
                .errors
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            errs.remove(share_id);
        }

        {
            let mut cfg = self
                .config_store
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let before = cfg.shares.len();
            cfg.shares.retain(|s| s.share_id != share_id);
            anyhow::ensure!(cfg.shares.len() != before, "未找到指定的共享条目");
            config::save_config(&cfg)?;
        }

        (self.on_changed)();
        Ok(())
    }

    /// Stops all running local share SFTP processes cleanly.
    pub async fn stop_all(&self) {
        let _guard = self.op_lock.lock().await;
        let active_handles: Vec<(String, ActiveShare)> = {
            let mut map = self
                .active
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            map.drain().collect()
        };

        if let Some(ref engine) = self.engine {
            for (_, entry) in active_handles {
                let _ = engine.stop_share(&entry.handle).await;
            }
        }
        (self.on_changed)();
    }

    /// Returns UI-facing views of all configured local shares with live process status.
    pub fn list_views(&self) -> Vec<LocalShareView> {
        let shares: Vec<LocalShareConfig> = {
            let cfg = self
                .config_store
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            cfg.shares.clone()
        };
        let active = self
            .active
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let errors = self
            .errors
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        shares
            .into_iter()
            .map(|s| {
                let runtime = active.get(&s.share_id);
                let running = runtime.is_some_and(|a| a.handle.is_alive());
                let sftp_port = runtime.filter(|a| a.handle.is_alive()).map(|a| a.handle.port);
                let error = if running {
                    None
                } else {
                    errors.get(&s.share_id).cloned()
                };
                LocalShareView {
                    share_id: s.share_id,
                    name: s.name,
                    path: s.path,
                    read_only: s.read_only,
                    enabled: s.enabled,
                    running,
                    sftp_port,
                    error,
                }
            })
            .collect()
    }

    /// Returns only enabled and currently live shares for peers via `/api/v1/info`.
    pub fn get_remote_views(&self) -> Vec<RemoteShareView> {
        let shares: Vec<LocalShareConfig> = {
            let cfg = self
                .config_store
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            cfg.shares.clone()
        };
        let active = self
            .active
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        shares
            .into_iter()
            .filter(|s| s.enabled)
            .filter_map(|s| {
                let runtime = active.get(&s.share_id)?;
                if !runtime.handle.is_alive() {
                    return None;
                }
                Some(RemoteShareView {
                    share_id: s.share_id,
                    name: s.name,
                    read_only: s.read_only,
                    sftp_port: runtime.handle.port,
                    online: true,
                })
            })
            .collect()
    }

    /// Returns the decrypted plaintext password for a share if available.
    pub fn get_share_password(&self, share_id: &str) -> Option<String> {
        {
            let active = self
                .active
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(entry) = active.get(share_id) {
                return Some(entry.password.clone());
            }
        }

        let encrypted = {
            let cfg = self
                .config_store
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            cfg.shares
                .iter()
                .find(|s| s.share_id == share_id)
                .map(|s| s.password_dpapi.clone())
        }?;

        crypto::dpapi_decrypt(&encrypted).ok()
    }

    /// Returns the number of live running local shares.
    pub fn running_count(&self) -> usize {
        let active = self
            .active
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        active.values().filter(|a| a.handle.is_alive()).count()
    }

    fn view_for_id(&self, share_id: &str) -> Option<LocalShareView> {
        self.list_views()
            .into_iter()
            .find(|v| v.share_id == share_id)
    }

    fn allocate_sftp_port(&self) -> anyhow::Result<u16> {
        let used_ports: HashSet<u16> = {
            let active = self
                .active
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            active.values().map(|a| a.handle.port).collect()
        };

        for port in SFTP_PORT_MIN..=SFTP_PORT_MAX {
            if used_ports.contains(&port) {
                continue;
            }
            if TcpListener::bind(("0.0.0.0", port)).is_ok() {
                return Ok(port);
            }
        }

        anyhow::bail!(
            "SFTP 端口池 ({SFTP_PORT_MIN}-{SFTP_PORT_MAX}) 已耗尽，无法分配新共享端口"
        )
    }

    async fn start_share_locked(&self, share: &LocalShareConfig) -> anyhow::Result<()> {
        let Some(ref engine) = self.engine else {
            let msg = "未找到 rclone 组件，请检查安装目录".to_string();
            let mut errs = self
                .errors
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            errs.insert(share.share_id.clone(), msg.clone());
            anyhow::bail!(msg);
        };

        let check_path = win_platform::normalize_share_path(&share.path);
        if !Path::new(&check_path).exists() {
            let msg = format!("路径不存在: {}", share.path);
            let mut errs = self
                .errors
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            errs.insert(share.share_id.clone(), msg.clone());
            anyhow::bail!(msg);
        }

        let password = match crypto::dpapi_decrypt(&share.password_dpapi) {
            Ok(p) => p,
            Err(err) => {
                let msg = format!("无法解密共享密码: {err}");
                let mut errs = self
                    .errors
                    .write()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                errs.insert(share.share_id.clone(), msg.clone());
                anyhow::bail!(msg);
            }
        };

        let port = match self.allocate_sftp_port() {
            Ok(p) => p,
            Err(err) => {
                let msg = err.to_string();
                let mut errs = self
                    .errors
                    .write()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                errs.insert(share.share_id.clone(), msg.clone());
                return Err(err);
            }
        };

        let params = ShareStartParams {
            share_id: share.share_id.clone(),
            local_path: share.path.clone(),
            port,
            password: password.clone(),
            read_only: share.read_only,
        };

        match engine.start_share(params).await {
            Ok(handle) => {
                {
                    let mut map = self
                        .active
                        .write()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    map.insert(share.share_id.clone(), ActiveShare { handle, password });
                }
                {
                    let mut errs = self
                        .errors
                        .write()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    errs.remove(&share.share_id);
                }
                Ok(())
            }
            Err(err) => {
                let msg = err.to_string();
                let mut errs = self
                    .errors
                    .write()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                errs.insert(share.share_id.clone(), msg);
                Err(err)
            }
        }
    }

    async fn stop_share_locked(&self, share_id: &str) {
        let taken = {
            let mut map = self
                .active
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            map.remove(share_id)
        };
        if let (Some(entry), Some(ref engine)) = (taken, &self.engine) {
            if let Err(err) = engine.stop_share(&entry.handle).await {
                tracing::warn!("error stopping share {share_id}: {err}");
            }
        }
    }
}

impl LocalShareLookup for ShareManager {
    fn device_identity(&self) -> (String, String) {
        let cfg = self
            .config_store
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        (
            cfg.settings.device_id.clone(),
            cfg.settings.device_name.clone(),
        )
    }

    fn running_remote_views(&self) -> Vec<RemoteShareView> {
        self.get_remote_views()
    }

    fn get_share_password(&self, share_id: &str) -> Option<String> {
        ShareManager::get_share_password(self, share_id)
    }

    fn is_share_online(&self, share_id: &str) -> bool {
        let enabled = {
            let cfg = self
                .config_store
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            cfg.shares
                .iter()
                .any(|s| s.share_id == share_id && s.enabled)
        };
        if !enabled {
            return false;
        }
        let active = self
            .active
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        active.get(share_id).is_some_and(|a| a.handle.is_alive())
    }
}

impl DiscoveryBeaconSource for ShareManager {
    fn current_beacon(&self) -> DiscoveryBeacon {
        let (device_id, device_name, control_port) = {
            let cfg = self
                .config_store
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            (
                cfg.settings.device_id.clone(),
                cfg.settings.device_name.clone(),
                cfg.settings.control_port,
            )
        };

        DiscoveryBeacon {
            v: 1,
            device_id,
            device_name,
            control_port,
            share_count: self.running_count(),
            ts: Utc::now().timestamp_millis(),
        }
    }

    fn own_device_id(&self) -> String {
        let cfg = self
            .config_store
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        cfg.settings.device_id.clone()
    }
}
