use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use anyhow::Context;
use tokio::sync::{broadcast, Mutex as AsyncMutex, Notify};
use tokio::task::JoinSet;
use uuid::Uuid;

use crate::config;
use crate::crypto;
use crate::engine::{MountEngine, MountHandle, MountStartParams};
use crate::models::{
    MountShareInput, MountState, MountStatusView, PeerView, PersistedConfig, SavedMountConfig,
};
use crate::network::control_api;
use crate::network::discovery::{DiscoveryService, PeerDiscoveredEvent};
use crate::platform;

const HEARTBEAT_INTERVAL: Duration = Duration::from_millis(1500);
const RECONNECT_POLL_INTERVAL: Duration = Duration::from_secs(3);

type StateChangedCallback = Arc<dyn Fn() + Send + Sync>;

struct MountRuntime {
    config: SavedMountConfig,
    state: MountState,
    speed_bytes_per_sec: u64,
    error: Option<String>,
    session_password: Option<String>,
    handle: Option<Arc<MountHandle>>,
    generation: u64,
    reconnect_in_flight: bool,
}

impl MountRuntime {
    fn to_view(&self) -> MountStatusView {
        MountStatusView {
            mount_id: self.config.mount_id.clone(),
            device_id: self.config.device_id.clone(),
            device_name: self.config.device_name.clone(),
            share_id: self.config.share_id.clone(),
            share_name: self.config.share_name.clone(),
            ip: self.config.last_ip.clone(),
            control_port: self.config.control_port,
            mount_path: self.config.mount_path.clone(),
            drive_letter: self.config.drive_letter.clone(),
            state: self.state,
            auto_mount: self.config.auto_mount,
            is_manual: self.config.is_manual,
            has_saved_password: self.config.password_dpapi.is_some(),
            read_only: self.config.read_only,
            speed_bytes_per_sec: self.speed_bytes_per_sec,
            error: self.error.clone(),
        }
    }
}

struct InFlightGuard {
    mounts: Arc<RwLock<HashMap<String, MountRuntime>>>,
    mount_id: String,
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        let mut map = self
            .mounts
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(entry) = map.get_mut(&self.mount_id) {
            entry.reconnect_in_flight = false;
        }
    }
}

/// Manages remote SFTP mounts, heartbeat watchdogs, and automatic LAN/IP-change reconnection.
pub struct MountManager {
    config_store: Arc<Mutex<PersistedConfig>>,
    #[cfg(test)]
    test_config_path: Option<std::path::PathBuf>,
    #[cfg(all(test, target_os = "windows"))]
    assume_winfsp_for_test: bool,
    engine: Option<Arc<dyn MountEngine>>,
    discovery: Arc<DiscoveryService>,
    mounts: Arc<RwLock<HashMap<String, MountRuntime>>>,
    op_lock: AsyncMutex<()>,
    reconnect_notify: Arc<Notify>,
    on_changed: StateChangedCallback,
}

#[cfg(target_os = "macos")]
fn default_mount_path(name: &str, id: &str) -> std::path::PathBuf {
    let name = crate::engine::rclone::sanitize_volname(name);
    let short: String = id.chars().filter(char::is_ascii_alphanumeric).take(8).collect();
    platform::default_mounts_root().join(format!("{name}-{short}"))
}

impl MountManager {
    /// Creates `MountManager` from persisted mount configurations and launches the auto-reconnect loop.
    pub fn new(
        config_store: Arc<Mutex<PersistedConfig>>,
        engine: Option<Arc<dyn MountEngine>>,
        discovery: Arc<DiscoveryService>,
        on_changed: StateChangedCallback,
    ) -> Arc<Self> {
        Self::new_inner(
            config_store,
            #[cfg(test)]
            None,
            #[cfg(test)]
            false,
            engine,
            discovery,
            on_changed,
        )
    }

    fn new_inner(
        config_store: Arc<Mutex<PersistedConfig>>,
        #[cfg(test)] test_config_path: Option<std::path::PathBuf>,
        #[cfg(test)] _assume_winfsp_for_test: bool,
        engine: Option<Arc<dyn MountEngine>>,
        discovery: Arc<DiscoveryService>,
        on_changed: StateChangedCallback,
    ) -> Arc<Self> {
        let initial_mounts = {
            let cfg = config_store
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let mut map = HashMap::new();
            for m in &cfg.mounts {
                let decrypted = m
                    .password_dpapi
                    .as_deref()
                    .and_then(|enc| crypto::dpapi_decrypt(enc).ok());
                let initial_state = if m.auto_mount && decrypted.is_some() {
                    MountState::Reconnecting
                } else {
                    MountState::Disconnected
                };
                map.insert(
                    m.mount_id.clone(),
                    MountRuntime {
                        config: m.clone(),
                        state: initial_state,
                        speed_bytes_per_sec: 0,
                        error: None,
                        session_password: decrypted,
                        handle: None,
                        generation: 1,
                        reconnect_in_flight: false,
                    },
                );
            }
            map
        };

        let manager = Arc::new(Self {
            config_store,
            #[cfg(test)]
            test_config_path,
            #[cfg(all(test, target_os = "windows"))]
            assume_winfsp_for_test: _assume_winfsp_for_test,
            engine,
            discovery,
            mounts: Arc::new(RwLock::new(initial_mounts)),
            op_lock: AsyncMutex::new(()),
            reconnect_notify: Arc::new(Notify::new()),
            on_changed,
        });

        let mgr_bg = Arc::clone(&manager);
        tokio::spawn(async move {
            mgr_bg.run_auto_reconnect_loop().await;
        });

        manager
    }

    /// Returns active and saved mounts sorted by local target.
    pub fn list_views(&self) -> Vec<MountStatusView> {
        let map = self
            .mounts
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut list: Vec<MountStatusView> = map.values().map(MountRuntime::to_view).collect();
        list.sort_by(|a, b| {
            a.effective_mount_target()
                .cmp(b.effective_mount_target())
                .then_with(|| a.share_name.cmp(&b.share_name))
        });
        list
    }

    /// Local targets reserved by active or connecting mounts.
    pub fn claimed_drive_letters(&self) -> Vec<String> {
        let map = self
            .mounts
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        map.values()
            .filter(|m| {
                matches!(
                    m.state,
                    MountState::Mounted | MountState::Connecting | MountState::UnmountingOffline
                )
            })
            .map(|m| m.config.effective_mount_target().to_owned())
            .collect()
    }

    /// Checks the local target and verifies the share password before mounting.
    pub async fn mount_share(self: &Arc<Self>, input: MountShareInput) -> anyhow::Result<MountStatusView> {
        let _guard = self.op_lock.lock().await;

        let engine = self
            .engine
            .as_ref()
            .context("未找到 rclone 组件，请检查安装目录")?
            .clone();

        let mount_id = self.mounts.read().unwrap().values()
            .find(|m| m.config.device_id == input.device_id && m.config.share_id == input.share_id)
            .map(|m| m.config.mount_id.clone())
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        let (drive_letter, mount_path) = self.validate_target(
            &mount_id, &input.share_name, &input.drive_letter, input.mount_path.as_deref(),
        )?;

        let peer_info = control_api::fetch_peer_info(&input.ip, input.control_port)
            .await
            .with_context(|| format!("无法连接到设备 {}:{}", input.ip, input.control_port))?;

        let remote_share = peer_info
            .shares
            .iter()
            .find(|s| s.share_id == input.share_id && s.online)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("SHARE_OFFLINE"))?;

        let verify = control_api::verify_share_password(
            &input.ip,
            input.control_port,
            &input.share_id,
            &input.password,
        )
        .await
        .with_context(|| format!("密码校验请求失败 ({}:{})", input.ip, input.control_port))?;

        if !verify.ok {
            match verify.reason.as_deref() {
                Some("share_offline") => anyhow::bail!("SHARE_OFFLINE"),
                Some("invalid_password") | None => anyhow::bail!("INVALID_PASSWORD"),
                Some(reason) => anyhow::bail!("校验失败: {reason}"),
            }
        }

        // Stop any previous mount handle for this exact mount_id only after auth succeeds.
        self.stop_existing_runtime(&mount_id).await?;

        let password_dpapi = if input.remember_password {
            Some(
                crypto::dpapi_encrypt(&input.password)
                    .context("保存密码失败")?,
            )
        } else {
            None
        };

        let saved_cfg = SavedMountConfig {
            mount_id: mount_id.clone(),
            device_id: input.device_id,
            device_name: peer_info.device_name,
            share_id: input.share_id,
            share_name: remote_share.name.clone(),
            last_ip: input.ip.clone(),
            control_port: input.control_port,
            drive_letter: drive_letter.clone(),
            mount_path: mount_path.clone(),
            password_dpapi,
            auto_mount: input.auto_mount,
            is_manual: input.is_manual,
            read_only: remote_share.read_only,
        };

        let prev_runtime = {
            let mut map = self
                .mounts
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let prev = map.get(&mount_id).map(|r| (r.config.clone(), r.state, r.generation));
            let next_gen = prev.as_ref().map_or(1, |(_, _, g)| g + 1);
            map.insert(
                mount_id.clone(),
                MountRuntime {
                    config: saved_cfg.clone(),
                    state: MountState::Connecting,
                    speed_bytes_per_sec: 0,
                    error: None,
                    session_password: Some(input.password.clone()),
                    handle: None,
                    generation: next_gen,
                    reconnect_in_flight: false,
                },
            );
            prev
        };
        (self.on_changed)();

        let params = MountStartParams {
            mount_id: mount_id.clone(),
            ip: input.ip.clone(),
            sftp_port: remote_share.sftp_port,
            password: input.password.clone(),
            drive_letter,
            mount_path,
            volname: remote_share.name,
            read_only: remote_share.read_only,
        };

        let handle = match engine.start_mount(params).await {
            Ok(h) => Arc::new(h),
            Err(err) => {
                {
                    let mut map = self
                        .mounts
                        .write()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    if let Some((old_cfg, _, _)) = prev_runtime {
                        if let Some(entry) = map.get_mut(&mount_id) {
                            entry.config = old_cfg;
                            entry.state = MountState::Disconnected;
                            entry.error = Some(err.to_string());
                        }
                    } else {
                        map.remove(&mount_id);
                    }
                }
                (self.on_changed)();
                return Err(err);
            }
        };

        let saved = self.upsert_saved_config(saved_cfg.clone());

        let (view, gen) = {
            let mut map = self
                .mounts
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let entry = map.get_mut(&mount_id).context("mount runtime vanished")?;
            entry.config = saved_cfg.clone();
            entry.handle = Some(Arc::clone(&handle));
            entry.state = MountState::Mounted;
            entry.speed_bytes_per_sec = 0;
            entry.error = None;
            entry.generation += 1;
            (entry.to_view(), entry.generation)
        };

        self.spawn_watchdog(mount_id, gen, saved_cfg.last_ip, saved_cfg.control_port, saved_cfg.device_id);
        (self.on_changed)();
        saved?;
        Ok(view)
    }

    /// Cleanly unmounts an active virtual drive and transitions it to `Disconnected`.
    pub async fn unmount_share(&self, mount_id: &str) -> anyhow::Result<()> {
        let _guard = self.op_lock.lock().await;
        let result = self.stop_existing_runtime(mount_id).await;
        (self.on_changed)();
        result
    }

    /// Unmounts every currently active virtual drive (e.g. from the system tray "全部卸载" action).
    pub async fn unmount_all(&self) {
        let _guard = self.op_lock.lock().await;
        let ids: Vec<String> = {
            let map = self
                .mounts
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            map.iter()
                .filter(|(_, r)| r.state != MountState::Disconnected)
                .map(|(id, _)| id.clone())
                .collect()
        };

        for id in ids {
            if let Err(err) = self.stop_existing_runtime(&id).await {
                tracing::warn!("error stopping mount {id}: {err}");
            }
        }
        (self.on_changed)();
    }

    /// Manually reconnects a disconnected, reconnecting, or auth-failed mount.
    pub async fn reconnect_mount(
        self: &Arc<Self>,
        mount_id: &str,
        password_opt: Option<String>,
    ) -> anyhow::Result<MountStatusView> {
        let _guard = self.op_lock.lock().await;

        let engine = self
            .engine
            .as_ref()
            .context("未找到 rclone 组件，请检查安装目录")?
            .clone();

        let (mut cfg, existing_pass, has_handle) = {
            let map = self
                .mounts
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let entry = map.get(mount_id).context("未找到指定的挂载记录")?;
            let cached = entry.session_password.clone().or_else(|| {
                entry
                    .config
                    .password_dpapi
                    .as_deref()
                    .and_then(|enc| crypto::dpapi_decrypt(enc).ok())
            });
            (entry.config.clone(), cached, entry.handle.is_some())
        };

        let supplied_new_password = password_opt.filter(|p| !p.is_empty());
        let password = supplied_new_password
            .clone()
            .or(existing_pass)
            .ok_or_else(|| anyhow::anyhow!("INVALID_PASSWORD"))?;

        // Check discovery table first for latest IP if peer moved via DHCP.
        let (target_ip, target_port) = self.resolve_latest_peer_endpoint(&cfg);

        (cfg.drive_letter, cfg.mount_path) = self.validate_target(
            mount_id, &cfg.share_name, &cfg.drive_letter, cfg.mount_path.as_deref(),
        )?;

        let peer_info = control_api::fetch_peer_info(&target_ip, target_port)
            .await
            .with_context(|| format!("无法连接到设备 {target_ip}:{target_port}"))?;

        let remote_share = peer_info
            .shares
            .iter()
            .find(|s| s.share_id == cfg.share_id && s.online)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("SHARE_OFFLINE"))?;

        let verify = control_api::verify_share_password(
            &target_ip,
            target_port,
            &cfg.share_id,
            &password,
        )
        .await
        .with_context(|| format!("密码校验失败 ({target_ip}:{target_port})"))?;

        if !verify.ok {
            if verify.reason.as_deref() == Some("share_offline") {
                anyhow::bail!("SHARE_OFFLINE");
            }
            {
                let mut map = self
                    .mounts
                    .write()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if let Some(entry) = map.get_mut(mount_id) {
                    entry.state = MountState::AuthFailed;
                    entry.error = Some("INVALID_PASSWORD".to_string());
                }
            }
            (self.on_changed)();
            anyhow::bail!("INVALID_PASSWORD");
        }

        // Only tear down any prior handle after connectivity and password checks pass.
        if has_handle {
            self.stop_existing_runtime(mount_id).await?;
        }

        if let Some(ref new_pass) = supplied_new_password {
            if cfg.password_dpapi.is_some() {
                cfg.password_dpapi = Some(crypto::dpapi_encrypt(new_pass)?);
            }
        }
        cfg.last_ip = target_ip.clone();
        cfg.control_port = target_port;
        cfg.device_name = peer_info.device_name;
        cfg.share_name = remote_share.name.clone();
        cfg.read_only = remote_share.read_only;

        {
            let mut map = self
                .mounts
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(entry) = map.get_mut(mount_id) {
                entry.config = cfg.clone();
                entry.state = MountState::Connecting;
                entry.error = None;
                entry.session_password = Some(password.clone());
                entry.generation += 1;
            }
        }
        (self.on_changed)();

        let params = MountStartParams {
            mount_id: cfg.mount_id.clone(),
            ip: target_ip.clone(),
            sftp_port: remote_share.sftp_port,
            password,
            drive_letter: cfg.drive_letter.clone(),
            mount_path: cfg.mount_path.clone(),
            volname: remote_share.name,
            read_only: remote_share.read_only,
        };

        let handle = match engine.start_mount(params).await {
            Ok(h) => Arc::new(h),
            Err(err) => {
                {
                    let mut map = self
                        .mounts
                        .write()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    if let Some(entry) = map.get_mut(mount_id) {
                        entry.state = MountState::Disconnected;
                        entry.error = Some(err.to_string());
                    }
                }
                (self.on_changed)();
                return Err(err);
            }
        };

        let saved = self.upsert_saved_config(cfg.clone());

        let (view, gen) = {
            let mut map = self
                .mounts
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let entry = map.get_mut(mount_id).context("mount runtime vanished")?;
            entry.handle = Some(Arc::clone(&handle));
            entry.state = MountState::Mounted;
            entry.speed_bytes_per_sec = 0;
            entry.error = None;
            entry.generation += 1;
            (entry.to_view(), entry.generation)
        };

        self.spawn_watchdog(
            mount_id.to_string(),
            gen,
            cfg.last_ip,
            cfg.control_port,
            cfg.device_id,
        );
        (self.on_changed)();
        saved?;
        Ok(view)
    }

    /// Stops a mount if active and removes its saved entry from persisted configuration.
    pub async fn remove_saved_mount(&self, mount_id: &str) -> anyhow::Result<()> {
        let _guard = self.op_lock.lock().await;
        self.stop_existing_runtime(mount_id).await?;

        {
            let mut map = self
                .mounts
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            map.remove(mount_id);
        }

        {
            let mut cfg = self
                .config_store
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            cfg.mounts.retain(|m| m.mount_id != mount_id);
            self.save_persisted_config(&cfg)?;
        }

        (self.on_changed)();
        Ok(())
    }

    /// Stops all running mount processes cleanly before application exit.
    pub async fn stop_all_mounts(&self) {
        let _guard = self.op_lock.lock().await;
        let handles: Vec<Arc<MountHandle>> = {
            let mut map = self
                .mounts
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let mut list = Vec::new();
            for entry in map.values_mut() {
                entry.generation += 1;
                entry.speed_bytes_per_sec = 0;
                if let Some(h) = entry.handle.take() {
                    list.push(h);
                }
                entry.state = MountState::Disconnected;
            }
            list
        };

        if let Some(ref engine) = self.engine {
            let mut join_set = JoinSet::new();
            for handle in handles {
                let eng = Arc::clone(engine);
                join_set.spawn(async move {
                    if let Err(err) = eng.stop_mount(&handle).await {
                        tracing::warn!("error stopping mount {}: {err}", handle.mount_id);
                    }
                });
            }
            while join_set.join_next().await.is_some() {}
        }
    }

    async fn stop_existing_runtime(&self, mount_id: &str) -> anyhow::Result<()> {
        let taken_handle = {
            let mut map = self
                .mounts
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(entry) = map.get_mut(mount_id) {
                entry.generation += 1;
                entry.state = MountState::Disconnected;
                entry.speed_bytes_per_sec = 0;
                entry.error = None;
                entry.handle.take()
            } else {
                None
            }
        };

        if let (Some(handle), Some(ref engine)) = (taken_handle, &self.engine) {
            engine.stop_mount(&handle).await?;
        }
        Ok(())
    }

    fn validate_target(
        &self,
        id: &str,
        _name: &str,
        _letter: &str,
        _path: Option<&str>,
    ) -> anyhow::Result<(String, Option<String>)> {
        #[cfg(target_os = "windows")]
        let (letter, path, busy_error) = {
            anyhow::ensure!(self.is_winfsp_installed(), "WINFSP_NOT_INSTALLED");
            let ch = platform::parse_drive_letter(_letter)
                .with_context(|| format!("无效盘符: {_letter}"))?;
            (ch.to_string(), None::<String>, "DRIVE_IN_USE")
        };
        #[cfg(target_os = "macos")]
        let (letter, path, busy_error) = {
            let dir = match _path.filter(|s| !s.trim().is_empty()) {
                Some(raw) => std::path::PathBuf::from(raw),
                None => default_mount_path(_name, id),
            };
            let dir = platform::normalize_mount_path(&dir)?;
            (
                String::new(),
                Some(dir.to_string_lossy().into_owned()),
                "MOUNT_PATH_IN_USE",
            )
        };
        let target = path.as_deref().unwrap_or(&letter);
        let owns_target = {
            let map = self.mounts.read().unwrap();
            let mut owns = false;
            for m in map.values() {
                if m.config
                    .effective_mount_target()
                    .eq_ignore_ascii_case(target)
                {
                    if m.config.mount_id == id {
                        owns = m.handle.is_some();
                    } else if matches!(
                        m.state,
                        MountState::Mounted
                            | MountState::Connecting
                            | MountState::UnmountingOffline
                    ) {
                        anyhow::bail!(busy_error);
                    }
                }
            }
            owns
        };
        if !owns_target {
            #[cfg(target_os = "windows")]
            let busy = platform::is_drive_letter_in_use(target);
            #[cfg(target_os = "macos")]
            let busy = platform::is_mountpoint_active(std::path::Path::new(target));
            anyhow::ensure!(!busy, busy_error);
        }
        Ok((letter, path))
    }

    fn resolve_latest_peer_endpoint(&self, cfg: &SavedMountConfig) -> (String, u16) {
        let peers: Vec<PeerView> = self.discovery.list_peers();
        if let Some(peer) = peers
            .into_iter()
            .find(|p| p.device_id == cfg.device_id && p.online)
        {
            return (peer.ip, peer.control_port);
        }
        (cfg.last_ip.clone(), cfg.control_port)
    }

    #[cfg(target_os = "windows")]
    fn is_winfsp_installed(&self) -> bool {
        #[cfg(test)]
        if self.assume_winfsp_for_test {
            return true;
        }
        platform::detect_winfsp().0
    }

    fn save_persisted_config(&self, cfg: &PersistedConfig) -> anyhow::Result<()> {
        #[cfg(test)]
        if let Some(ref path) = self.test_config_path {
            return config::save_config_to(path, cfg);
        }
        config::save_config(cfg)
    }

    fn upsert_saved_config(&self, saved: SavedMountConfig) -> anyhow::Result<()> {
        let mut cfg = self
            .config_store
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(existing) = cfg.mounts.iter_mut().find(|m| m.mount_id == saved.mount_id) {
            if *existing == saved {
                return Ok(());
            }
            *existing = saved;
        } else {
            cfg.mounts.push(saved);
        }
        self.save_persisted_config(&cfg)
    }

    fn spawn_watchdog(
        self: &Arc<Self>,
        mount_id: String,
        expected_gen: u64,
        ip: String,
        control_port: u16,
        device_id: String,
    ) {
        let mgr = Arc::clone(self);
        tokio::spawn(async move {
            mgr.run_watchdog_loop(mount_id, expected_gen, ip, control_port, device_id)
                .await;
        });
    }

    async fn run_watchdog_loop(
        &self,
        mount_id: String,
        expected_gen: u64,
        ip: String,
        control_port: u16,
        device_id: String,
    ) {
        let mut tick = tokio::time::interval(HEARTBEAT_INTERVAL);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        tick.tick().await; // skip initial immediate tick

        let mut consecutive_failures: u8 = 0;
        let mut last_speed: u64 = 0;

        loop {
            tick.tick().await;

            let handle = {
                let map = self
                    .mounts
                    .read()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let Some(entry) = map.get(&mount_id) else {
                    return;
                };
                if entry.generation != expected_gen || entry.state != MountState::Mounted {
                    return;
                }
                match entry.handle {
                    Some(ref h) => Arc::clone(h),
                    None => return,
                }
            };

            let Some(ref engine) = self.engine else {
                return;
            };

            let alive = engine.is_mount_alive(&handle);
            let ping_fut = control_api::ping_peer_watchdog(&ip, control_port);
            let stats_fut = async {
                if alive {
                    engine.query_stats(&handle).await.ok()
                } else {
                    None
                }
            };

            let (ping_res, stats_opt) = tokio::join!(ping_fut, stats_fut);
            let ping_ok = match ping_res {
                Ok(resp) => resp.ok && (device_id.is_empty() || resp.device_id == device_id),
                Err(_) => false,
            };

            if ping_ok && alive {
                consecutive_failures = 0;
                let speed = stats_opt.map_or(0, |s| s.bytes_per_sec);
                if speed != last_speed {
                    last_speed = speed;
                    let updated = {
                        let mut map = self
                            .mounts
                            .write()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        if let Some(entry) = map.get_mut(&mount_id) {
                            if entry.generation == expected_gen && entry.state == MountState::Mounted
                            {
                                entry.speed_bytes_per_sec = speed;
                                true
                            } else {
                                false
                            }
                        } else {
                            false
                        }
                    };
                    if updated {
                        (self.on_changed)();
                    }
                }
                continue;
            }

            consecutive_failures = consecutive_failures.saturating_add(1);
            if consecutive_failures < 2 {
                continue;
            }

            let _guard = self.op_lock.lock().await;
            tracing::warn!(
                "mount {mount_id} hit 2 consecutive heartbeat failures; unmounting"
            );

            {
                let mut map = self
                    .mounts
                    .write()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let Some(entry) = map.get_mut(&mount_id) else {
                    return;
                };
                if entry.generation != expected_gen || entry.state != MountState::Mounted {
                    return;
                }
                entry.state = MountState::UnmountingOffline;
                entry.speed_bytes_per_sec = 0;
                entry.error = None;
            }
            (self.on_changed)();

            let _ = engine.stop_mount(&handle).await;

            {
                let mut map = self
                    .mounts
                    .write()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let Some(entry) = map.get_mut(&mount_id) else {
                    return;
                };
                if entry.generation != expected_gen {
                    return;
                }
                entry.handle = None;
                entry.state = MountState::Reconnecting;
                entry.speed_bytes_per_sec = 0;
                entry.error = None;
            }
            (self.on_changed)();
            self.reconnect_notify.notify_one();
            return;
        }
    }

    async fn run_auto_reconnect_loop(self: &Arc<Self>) {
        let mut peer_rx = self.discovery.subscribe();
        let mut poll_tick = tokio::time::interval(RECONNECT_POLL_INTERVAL);
        poll_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

        loop {
            tokio::select! {
                ev_res = peer_rx.recv() => {
                    match ev_res {
                        Ok(ev) => self.handle_peer_discovered(ev),
                        Err(broadcast::error::RecvError::Lagged(_)) => {
                            self.poll_reconnecting_mounts();
                        }
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                }
                _ = poll_tick.tick() => {
                    self.poll_reconnecting_mounts();
                }
                _ = self.reconnect_notify.notified() => {
                    self.poll_reconnecting_mounts();
                }
            }
        }
    }

    fn handle_peer_discovered(self: &Arc<Self>, ev: PeerDiscoveredEvent) {
        let mut candidates: Vec<(String, u64, Option<(u16, bool)>)> = Vec::new();
        let mut ip_changed = false;

        {
            let mut map = self
                .mounts
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            for entry in map.values_mut() {
                if entry.config.device_id != ev.device_id {
                    continue;
                }
                if entry.state == MountState::Reconnecting {
                    if entry.config.last_ip != ev.ip || entry.config.control_port != ev.control_port {
                        entry.config.last_ip = ev.ip.clone();
                        entry.config.control_port = ev.control_port;
                        ip_changed = true;
                    }
                    if !entry.reconnect_in_flight {
                        if let Some(share) = ev
                            .shares
                            .iter()
                            .find(|s| s.share_id == entry.config.share_id && s.online)
                        {
                            entry.reconnect_in_flight = true;
                            candidates.push((
                                entry.config.mount_id.clone(),
                                entry.generation,
                                Some((share.sftp_port, share.read_only)),
                            ));
                        }
                    }
                }
            }
        }

        if ip_changed {
            (self.on_changed)();
        }

        for (mount_id, expected_gen, share_meta) in candidates {
            let mgr = Arc::clone(self);
            let ip = ev.ip.clone();
            let port = ev.control_port;
            tokio::spawn(async move {
                mgr.attempt_reconnect_for_mount(mount_id, expected_gen, ip, port, share_meta)
                    .await;
            });
        }
    }

    fn poll_reconnecting_mounts(self: &Arc<Self>) {
        let candidates: Vec<(String, u64, String, u16)> = {
            let mut map = self
                .mounts
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let mut list = Vec::new();
            for entry in map.values_mut() {
                if entry.state == MountState::Reconnecting && !entry.reconnect_in_flight {
                    entry.reconnect_in_flight = true;
                    list.push((
                        entry.config.mount_id.clone(),
                        entry.generation,
                        entry.config.last_ip.clone(),
                        entry.config.control_port,
                    ));
                }
            }
            list
        };

        for (mount_id, expected_gen, ip, control_port) in candidates {
            let mgr = Arc::clone(self);
            tokio::spawn(async move {
                mgr.attempt_reconnect_for_mount(mount_id, expected_gen, ip, control_port, None)
                    .await;
            });
        }
    }

    async fn attempt_reconnect_for_mount(
        self: &Arc<Self>,
        mount_id: String,
        expected_gen: u64,
        ip: String,
        control_port: u16,
        known_share: Option<(u16, bool)>,
    ) {
        let _in_flight_guard = InFlightGuard {
            mounts: Arc::clone(&self.mounts),
            mount_id: mount_id.clone(),
        };

        let Some(ref engine) = self.engine else {
            return;
        };

        let (mut cfg, password) = {
            let mut map = self
                .mounts
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let Some(entry) = map.get_mut(&mount_id) else {
                return;
            };
            if entry.generation != expected_gen || entry.state != MountState::Reconnecting {
                return;
            }
            let pass = entry.session_password.clone().or_else(|| {
                entry
                    .config
                    .password_dpapi
                    .as_deref()
                    .and_then(|enc| crypto::dpapi_decrypt(enc).ok())
            });
            let Some(pass) = pass else {
                entry.state = MountState::AuthFailed;
                entry.error = Some("INVALID_PASSWORD".to_string());
                drop(map);
                (self.on_changed)();
                return;
            };
            (entry.config.clone(), pass)
        };

        let (sftp_port, read_only, latest_device_name, latest_share_name) =
            if let Some((port, ro)) = known_share {
                (port, ro, cfg.device_name.clone(), cfg.share_name.clone())
            } else {
                let Ok(info) = control_api::fetch_peer_info(&ip, control_port).await else {
                    return;
                };
                let Some(share) = info
                    .shares
                    .iter()
                    .find(|s| s.share_id == cfg.share_id && s.online)
                else {
                    return;
                };
                (
                    share.sftp_port,
                    share.read_only,
                    info.device_name,
                    share.name.clone(),
                )
            };

        let verify = match control_api::verify_share_password(&ip, control_port, &cfg.share_id, &password)
            .await
        {
            Ok(v) => v,
            Err(_) => return,
        };

        if !verify.ok {
            if verify.reason.as_deref() == Some("invalid_password") {
                let mut changed = false;
                {
                    let mut map = self
                        .mounts
                        .write()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    if let Some(entry) = map.get_mut(&mount_id) {
                        if entry.generation == expected_gen
                            && entry.state == MountState::Reconnecting
                        {
                            entry.state = MountState::AuthFailed;
                            entry.error = Some("INVALID_PASSWORD".to_string());
                            changed = true;
                        }
                    }
                }
                if changed {
                    (self.on_changed)();
                }
            }
            return;
        }

        let _guard = self.op_lock.lock().await;
        let target = self.validate_target(
            &mount_id, &cfg.share_name, &cfg.drive_letter, cfg.mount_path.as_deref(),
        );
        {
            let mut map = self.mounts.write().unwrap();
            let Some(entry) = map.get_mut(&mount_id) else {
                return;
            };
            if entry.generation != expected_gen || entry.state != MountState::Reconnecting {
                return;
            }
            match target {
                Ok((letter, path)) => {
                    cfg.drive_letter = letter;
                    cfg.mount_path = path;
                    entry.config.mount_path = cfg.mount_path.clone();
                }
                Err(err) => {
                    let message = err.to_string();
                    if entry.error.as_ref() != Some(&message) {
                        entry.error = Some(message);
                        drop(map);
                        (self.on_changed)();
                    }
                    return;
                }
            }
            entry.state = MountState::Connecting;
            entry.error = None;
        }
        (self.on_changed)();

        let params = MountStartParams {
            mount_id: cfg.mount_id.clone(),
            ip: ip.clone(),
            sftp_port,
            password,
            drive_letter: cfg.drive_letter.clone(),
            mount_path: cfg.mount_path.clone(),
            volname: latest_share_name.clone(),
            read_only,
        };

        let handle = match engine.start_mount(params).await {
            Ok(h) => Arc::new(h),
            Err(err) => {
                tracing::debug!("auto-reconnect start_mount failed for {mount_id}: {err}");
                {
                    let mut map = self
                        .mounts
                        .write()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    if let Some(entry) = map.get_mut(&mount_id) {
                        if entry.generation == expected_gen && entry.state == MountState::Connecting
                        {
                            entry.state = MountState::Reconnecting;
                        }
                    }
                }
                (self.on_changed)();
                return;
            }
        };

        let mut updated_cfg = cfg.clone();
        updated_cfg.last_ip = ip.clone();
        updated_cfg.control_port = control_port;
        updated_cfg.device_name = latest_device_name;
        updated_cfg.share_name = latest_share_name;
        updated_cfg.read_only = read_only;

        let new_gen: Option<u64> = {
            let mut map = self
                .mounts
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            match map.get_mut(&mount_id) {
                Some(entry)
                    if entry.generation == expected_gen
                        && entry.state == MountState::Connecting =>
                {
                    entry.config = updated_cfg.clone();
                    entry.handle = Some(Arc::clone(&handle));
                    entry.state = MountState::Mounted;
                    entry.speed_bytes_per_sec = 0;
                    entry.error = None;
                    entry.generation += 1;
                    Some(entry.generation)
                }
                _ => None,
            }
        };

        let Some(new_gen) = new_gen else {
            let _ = engine.stop_mount(&handle).await;
            return;
        };

        let _ = self.upsert_saved_config(updated_cfg.clone());

        self.spawn_watchdog(
            mount_id,
            new_gen,
            updated_cfg.last_ip,
            updated_cfg.control_port,
            updated_cfg.device_id,
        );
        (self.on_changed)();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex as StdMutex;

    use crate::engine::{BoxFuture, MountStats};
    use crate::models::{DiscoveryBeacon, RemoteShareView};
    use crate::network::control_api::LocalShareLookup;
    use crate::network::discovery::DiscoveryBeaconSource;

    struct DummyBeaconSource(String);
    impl DiscoveryBeaconSource for DummyBeaconSource {
        fn current_beacon(&self) -> DiscoveryBeacon {
            DiscoveryBeacon {
                v: 1,
                device_id: self.0.clone(),
                device_name: "LocalTest".to_string(),
                control_port: 45821,
                share_count: 0,
                ts: 0,
            }
        }
        fn own_device_id(&self) -> String {
            self.0.clone()
        }
    }

    struct MockRemotePeer {
        device_id: String,
        device_name: String,
        share_id: String,
        password: String,
    }
    impl LocalShareLookup for MockRemotePeer {
        fn device_identity(&self) -> (String, String) {
            (self.device_id.clone(), self.device_name.clone())
        }
        fn running_remote_views(&self) -> Vec<RemoteShareView> {
            vec![RemoteShareView {
                share_id: self.share_id.clone(),
                name: "Movies".to_string(),
                read_only: false,
                sftp_port: 45830,
                online: true,
            }]
        }
        fn get_share_password(&self, share_id: &str) -> Option<String> {
            (share_id == self.share_id).then(|| self.password.clone())
        }
        fn is_share_online(&self, share_id: &str) -> bool {
            share_id == self.share_id
        }
    }

    struct MockMountEngine {
        started: Arc<AtomicBool>,
    }
    impl MountEngine for MockMountEngine {
        fn start_mount(&self, params: MountStartParams) -> BoxFuture<'_, anyhow::Result<MountHandle>> {
            self.started.store(true, Ordering::SeqCst);
            let child = Arc::new(StdMutex::new(None));
            Box::pin(async move {
                Ok(MountHandle {
                    mount_id: params.mount_id,
                    mount_path: params.mount_path,
                    drive_letter: params.drive_letter,
                    pid: 99999,
                    rc_port: 0,
                    rc_token: String::new(),
                    child,
                })
            })
        }
        fn stop_mount<'a>(&'a self, _handle: &'a MountHandle) -> BoxFuture<'a, anyhow::Result<()>> {
            Box::pin(async { Ok(()) })
        }
        fn query_stats<'a>(&'a self, _handle: &'a MountHandle) -> BoxFuture<'a, anyhow::Result<MountStats>> {
            Box::pin(async { Ok(MountStats { bytes_per_sec: 0 }) })
        }
        fn is_mount_alive(&self, _handle: &MountHandle) -> bool {
            true
        }
    }

    fn test_drive_letter() -> String {
        #[cfg(target_os = "windows")]
        return platform::list_free_drive_letters()
            .into_iter()
            .next()
            .expect("free drive letter");
        #[cfg(target_os = "macos")]
        return "Z".to_string();
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn generated_paths_are_managed_and_distinct() {
        let a = default_mount_path("共享:/Movies", "12345678-1234");
        assert_eq!(
            a,
            platform::default_mounts_root().join("共享__Movies-12345678")
        );
        assert_ne!(a, default_mount_path("共享:/Movies", "abcdef12-1234"));
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn mount_target_rejects_normalized_conflicts() {
        let mut cfg = config::default_config();
        let legacy: SavedMountConfig = serde_json::from_value(serde_json::json!({
            "mountId": "original", "deviceId": "peer", "deviceName": "NAS",
            "shareId": "share", "shareName": "Docs", "lastIp": "127.0.0.1",
            "controlPort": 45821, "driveLetter": "Z", "autoMount": false,
            "isManual": false, "readOnly": false
        }))
        .unwrap();
        assert_eq!(legacy.mount_path, None);
        cfg.mounts.push(legacy);
        let store = Arc::new(Mutex::new(cfg));
        let changed: StateChangedCallback = Arc::new(|| {});
        let discovery = DiscoveryService::new_idle_for_test(
            Arc::new(DummyBeaconSource("test".into())),
            store.clone(),
            changed.clone(),
        );
        let mgr = MountManager::new(store, None, discovery, changed);
        let (_, path) = mgr.validate_target("original", "Docs", "", None).unwrap();
        let path = path.unwrap();
        {
            let mut mounts = mgr.mounts.write().unwrap();
            let runtime = mounts.get_mut("original").unwrap();
            runtime.config.mount_path = Some(path.clone());
            runtime.state = MountState::Connecting;
        }
        assert_eq!(mgr.claimed_drive_letters(), vec![path.clone()]);
        let alias = format!("{path}/./");
        let err = mgr
            .validate_target("other", "Docs", "", Some(&alias))
            .unwrap_err();
        assert_eq!(err.to_string(), "MOUNT_PATH_IN_USE");
        assert!(mgr.validate_target("other", "Docs", "", None).is_ok());
    }

    #[tokio::test]
    async fn auto_reconnect_persists_new_peer_ip_after_discovery_event() {
        let temp_dir = std::env::temp_dir().join(format!("momount_mgr_test_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let cfg_path = temp_dir.join("config.json");

        let peer_lookup = Arc::new(MockRemotePeer {
            device_id: "remote-dev-1".to_string(),
            device_name: "RemoteBox".to_string(),
            share_id: "share-1".to_string(),
            password: "secret".to_string(),
        });
        let (port, server_handle) = control_api::test_server(peer_lookup).await;

        let letter = test_drive_letter();
        let enc_pass = crypto::dpapi_encrypt("secret").expect("dpapi encrypt");

        let mut initial_cfg = config::default_config();
        initial_cfg.mounts.push(SavedMountConfig {
            mount_id: "m-1".to_string(),
            device_id: "remote-dev-1".to_string(),
            device_name: "RemoteBox".to_string(),
            share_id: "share-1".to_string(),
            share_name: "Movies".to_string(),
            last_ip: "192.0.2.99".to_string(), // stale IP before DHCP change
            control_port: port,
            drive_letter: letter,
            mount_path: None,
            password_dpapi: Some(enc_pass),
            auto_mount: true,
            is_manual: false,
            read_only: false,
        });
        config::save_config_to(&cfg_path, &initial_cfg).unwrap();

        let cfg_store = Arc::new(Mutex::new(initial_cfg));
        let on_changed: StateChangedCallback = Arc::new(|| {});
        let discovery = DiscoveryService::new_idle_for_test(
            Arc::new(DummyBeaconSource("local-test-dev".to_string())),
            Arc::clone(&cfg_store),
            Arc::clone(&on_changed),
        );
        let started = Arc::new(AtomicBool::new(false));
        let engine: Arc<dyn MountEngine> = Arc::new(MockMountEngine {
            started: Arc::clone(&started),
        });

        let mgr = MountManager::new_inner(
            Arc::clone(&cfg_store),
            Some(cfg_path.clone()),
            true,
            Some(engine),
            discovery,
            on_changed,
        );

        // Simulate PeerDiscoveredEvent arriving with updated DHCP IP ("127.0.0.1")
        mgr.handle_peer_discovered(PeerDiscoveredEvent {
            device_id: "remote-dev-1".to_string(),
            ip: "127.0.0.1".to_string(),
            control_port: port,
            shares: vec![RemoteShareView {
                share_id: "share-1".to_string(),
                name: "Movies".to_string(),
                read_only: false,
                sftp_port: 45830,
                online: true,
            }],
        });

        // Wait briefly for spawned attempt_reconnect_for_mount to complete
        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        while tokio::time::Instant::now() < deadline {
            if started.load(Ordering::SeqCst) {
                let views = mgr.list_views();
                if views.first().is_some_and(|v| v.state == MountState::Mounted) {
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }

        let views = mgr.list_views();
        assert_eq!(views.len(), 1);
        assert_eq!(views[0].state, MountState::Mounted);
        assert_eq!(views[0].ip, "127.0.0.1");

        let reloaded = config::load_config_from(&cfg_path).expect("reload config");
        assert_eq!(reloaded.mounts.len(), 1);
        assert_eq!(reloaded.mounts[0].last_ip, "127.0.0.1");
        #[cfg(target_os = "macos")]
        assert_eq!(reloaded.mounts[0].mount_path, views[0].mount_path);

        if let Some(task) = server_handle {
            task.abort();
        }
        mgr.stop_all_mounts().await;
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[tokio::test]
    async fn reconnect_mount_preserves_auth_failed_when_peer_offline() {
        let temp_dir = std::env::temp_dir().join(format!("momount_mgr_auth_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let cfg_path = temp_dir.join("config.json");

        // Port zero is never a listening peer.
        let closed_port = 0;

        let letter = test_drive_letter();
        let enc_pass = crypto::dpapi_encrypt("old-pass").expect("dpapi encrypt");

        let mut initial_cfg = config::default_config();
        initial_cfg.mounts.push(SavedMountConfig {
            mount_id: "m-auth".to_string(),
            device_id: "remote-dev-2".to_string(),
            device_name: "OfflinePC".to_string(),
            share_id: "share-2".to_string(),
            share_name: "Docs".to_string(),
            last_ip: "127.0.0.1".to_string(),
            control_port: closed_port,
            drive_letter: letter,
            mount_path: None,
            password_dpapi: Some(enc_pass),
            auto_mount: false,
            is_manual: false,
            read_only: false,
        });
        config::save_config_to(&cfg_path, &initial_cfg).unwrap();

        let cfg_store = Arc::new(Mutex::new(initial_cfg));
        let on_changed: StateChangedCallback = Arc::new(|| {});
        let discovery = DiscoveryService::new_idle_for_test(
            Arc::new(DummyBeaconSource("local-test-dev".to_string())),
            Arc::clone(&cfg_store),
            Arc::clone(&on_changed),
        );
        let engine: Arc<dyn MountEngine> = Arc::new(MockMountEngine {
            started: Arc::new(AtomicBool::new(false)),
        });

        let mgr = MountManager::new_inner(
            Arc::clone(&cfg_store),
            Some(cfg_path),
            true,
            Some(engine),
            discovery,
            on_changed,
        );

        // Simulate prior AuthFailed state
        {
            let mut map = mgr.mounts.write().unwrap();
            let entry = map.get_mut("m-auth").unwrap();
            entry.state = MountState::AuthFailed;
            entry.error = Some("INVALID_PASSWORD".to_string());
        }

        let res = mgr.reconnect_mount("m-auth", Some("new-pass".to_string())).await;
        let err_str = res.expect_err("expected offline peer error").to_string();
        assert_ne!(err_str, "WINFSP_NOT_INSTALLED");

        let views = mgr.list_views();
        assert_eq!(views[0].state, MountState::AuthFailed);
        assert_eq!(views[0].error.as_deref(), Some("INVALID_PASSWORD"));

        mgr.stop_all_mounts().await;
        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}
