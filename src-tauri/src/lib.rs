pub mod commands;
pub mod config;
pub mod crypto;
pub mod engine;
pub mod manager;
pub mod models;
pub mod network;
pub mod tray;
pub mod updater;
pub mod platform;

use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use tauri::{AppHandle, Emitter, Manager, WindowEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tokio::sync::{mpsc, Mutex as AsyncMutex};
use tracing_subscriber::EnvFilter;

use crate::engine::rclone::RcloneEngine;
use crate::engine::{MountEngine, ShareEngine};
use crate::manager::mount_manager::MountManager;
use crate::manager::share_manager::ShareManager;
use crate::models::{AppStateSnapshot, PersistedConfig, SystemStatus};
use crate::network::control_api::{self, LocalShareLookup};
use crate::network::discovery::{DiscoveryBeaconSource, DiscoveryService};

/// Shared backend state registered with Tauri's state manager.
pub struct AppState {
    pub config_store: Arc<Mutex<PersistedConfig>>,
    pub rclone_engine: Option<Arc<RcloneEngine>>,
    pub share_manager: Arc<ShareManager>,
    pub discovery: Arc<DiscoveryService>,
    pub mount_manager: Arc<MountManager>,
    pub rclone_version: RwLock<Option<String>>,
    pub winfsp_install_lock: AsyncMutex<()>,
    pub update_lock: AsyncMutex<()>,
    pub is_quitting: AtomicBool,
    state_notify_tx: mpsc::Sender<()>,
}

impl AppState {
    /// Schedules a coalesced `momount://state-changed` broadcast and tray refresh.
    pub fn notify_state_changed(&self) {
        let _ = self.state_notify_tx.try_send(());
    }

    /// Probes and caches `rclone version` once if available.
    pub async fn ensure_rclone_version_probed(&self) {
        let already = self
            .rclone_version
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .is_some();
        if already {
            return;
        }
        if let Some(ref engine) = self.rclone_engine {
            if let Some(ver) = engine.probe_version().await {
                let mut guard = self
                    .rclone_version
                    .write()
                    .unwrap_or_else(|p| p.into_inner());
                *guard = Some(ver);
            }
        }
    }

    /// Builds `SystemStatus` synchronously (run via `spawn_blocking` from async contexts).
    pub fn build_system_status_blocking(&self) -> SystemStatus {
        let (winfsp_installed, winfsp_version) = platform::detect_winfsp();
        let rclone_available = self.rclone_engine.is_some();
        let rclone_version = self
            .rclone_version
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let vfs_cache_bytes = platform::compute_dir_size(&config::vfs_cache_root());
        let local_ips = platform::get_local_ipv4s();
        let control_port = self
            .config_store
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .settings
            .control_port;

        SystemStatus {
            platform: std::env::consts::OS.into(),
            mount_backend: if cfg!(target_os = "macos") { "nfsmount" } else { "winfsp" }.into(),
            #[cfg(target_os = "macos")]
            default_mounts_root: Some(platform::default_mounts_root().to_string_lossy().into_owned()),
            #[cfg(target_os = "windows")]
            default_mounts_root: None,
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            winfsp_installed,
            winfsp_version,
            rclone_available,
            rclone_version,
            vfs_cache_bytes,
            local_ips,
            control_port,
            firewall_rule_hint: format!("UDP 45820, TCP {control_port}, TCP 45830-45899"),
        }
    }

    /// Builds a full `AppStateSnapshot` synchronously (run via `spawn_blocking` from async contexts).
    pub fn build_snapshot_blocking(&self) -> AppStateSnapshot {
        let settings = self
            .config_store
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .settings
            .clone();
        let system_status = self.build_system_status_blocking();
        let local_shares = self.share_manager.list_views();
        let peers = self.discovery.list_peers();
        let mounts = self.mount_manager.list_views();

        AppStateSnapshot {
            settings,
            system_status,
            local_shares,
            peers,
            mounts,
        }
    }
}

/// Shows, unminimizes, and focuses the main application window.
pub fn show_main_window(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Regular);

    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// Hides the main window into the system tray (and removes the Dock icon on macOS).
fn hide_main_window_to_tray(app: &AppHandle, window: &tauri::WebviewWindow) {
    let _ = window.hide();
    #[cfg(target_os = "macos")]
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Accessory);
}

/// Stops all active mounts and local SFTP shares before exiting the Tauri application.
pub fn graceful_shutdown(app: AppHandle) {
    let Some(state) = app.try_state::<Arc<AppState>>() else {
        app.exit(0);
        return;
    };
    if state.is_quitting.swap(true, Ordering::SeqCst) {
        return;
    }

    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
    }

    let state_arc = Arc::clone(&state);
    tauri::async_runtime::spawn(async move {
        state_arc.mount_manager.stop_all_mounts().await;
        state_arc.share_manager.stop_all().await;
        app.exit(0);
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let env_filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info,momount=debug"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(env_filter)
        .with_target(false)
        .try_init();

    let start_minimized = std::env::args().any(|a| a == "--minimized");

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if !args.iter().any(|a| a == "--minimized") {
                show_main_window(app);
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec!["--minimized"]),
        ))
        .setup(move |app| {
            let app_handle = app.handle().clone();

            if let Some(win) = app.get_webview_window("main") {
                #[cfg(target_os = "windows")]
                if let Ok(hwnd) = win.hwnd() {
                    platform::apply_rounded_window_corners(hwnd.0);
                }
                if start_minimized {
                    hide_main_window_to_tray(&app_handle, &win);
                }
            }

            #[cfg(target_os = "macos")]
            if let Err(err) = platform::cleanup_stale_mounts(&platform::active_mounts_file()) {
                tracing::warn!("stale mount cleanup failed: {err}");
            }
            let mut persisted = config::load_config()?;
            if let Ok(enabled) = app.autolaunch().is_enabled() {
                if persisted.settings.autostart != enabled {
                    persisted.settings.autostart = enabled;
                    let _ = config::save_config(&persisted);
                }
            }

            let control_port = persisted.settings.control_port;
            let config_store = Arc::new(Mutex::new(persisted));

            let host_key_path = config::app_data_dir().join("sftp_host_key");
            let rclone_engine = RcloneEngine::resolve_rclone_path().and_then(|path| {
                match RcloneEngine::new(path, host_key_path) {
                    Ok(engine) => Some(Arc::new(engine)),
                    Err(err) => {
                        tracing::error!("failed to initialize RcloneEngine: {err}");
                        None
                    }
                }
            });

            if rclone_engine.is_none() {
                tracing::warn!("rclone binary was not found; sharing/mounting will be unavailable");
            }

            let (state_notify_tx, mut state_notify_rx) = mpsc::channel::<()>(16);
            let on_changed: Arc<dyn Fn() + Send + Sync> = {
                let tx = state_notify_tx.clone();
                Arc::new(move || {
                    let _ = tx.try_send(());
                })
            };

            let share_engine: Option<Arc<dyn ShareEngine>> = rclone_engine
                .as_ref()
                .map(|e| Arc::clone(e) as Arc<dyn ShareEngine>);
            let mount_engine: Option<Arc<dyn MountEngine>> = rclone_engine
                .as_ref()
                .map(|e| Arc::clone(e) as Arc<dyn MountEngine>);

            let share_manager = ShareManager::new(
                Arc::clone(&config_store),
                share_engine,
                Arc::clone(&on_changed),
            );

            // Runtime tasks require Tauri's active Tokio runtime handle.
            let app_state = tauri::async_runtime::block_on(async {
                let beacon_source: Arc<dyn DiscoveryBeaconSource> =
                    Arc::clone(&share_manager) as Arc<dyn DiscoveryBeaconSource>;
                let discovery = DiscoveryService::start(
                    beacon_source,
                    Arc::clone(&config_store),
                    Arc::clone(&on_changed),
                );

                let mount_manager = MountManager::new(
                    Arc::clone(&config_store),
                    mount_engine,
                    Arc::clone(&discovery),
                    Arc::clone(&on_changed),
                );

                let lookup: Arc<dyn LocalShareLookup> =
                    Arc::clone(&share_manager) as Arc<dyn LocalShareLookup>;
                let discovery_for_http = Arc::clone(&discovery);
                let on_peer_seen: control_api::PeerSeenCallback = Arc::new(move |ip| {
                    discovery_for_http.note_incoming_peer(ip);
                });
                let bind_addr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, control_port));
                match control_api::start_control_server_with_peer_hook(
                    bind_addr,
                    lookup,
                    Some(on_peer_seen),
                )
                .await
                {
                    Ok((addr, _handle)) => {
                        tracing::info!("control API server listening on {addr}");
                    }
                    Err(err) => {
                        tracing::error!("failed to bind control API server on {bind_addr}: {err}");
                    }
                }

                Arc::new(AppState {
                    config_store,
                    rclone_engine,
                    share_manager,
                    discovery,
                    mount_manager,
                    rclone_version: RwLock::new(None),
                    winfsp_install_lock: AsyncMutex::new(()),
                    update_lock: AsyncMutex::new(()),
                    is_quitting: AtomicBool::new(false),
                    state_notify_tx,
                })
            });

            app.manage(Arc::clone(&app_state));

            if let Err(err) = tray::init_tray(&app_handle, &app_state) {
                tracing::error!("failed to initialize system tray: {err}");
            }

            // Coalesced state-change broadcaster + tray menu refresher.
            {
                let state_for_events = Arc::clone(&app_state);
                let handle_for_events = app_handle.clone();
                tauri::async_runtime::spawn(async move {
                    while state_notify_rx.recv().await.is_some() {
                        while state_notify_rx.try_recv().is_ok() {}
                        let st = Arc::clone(&state_for_events);
                        if let Ok(snapshot) =
                            tokio::task::spawn_blocking(move || st.build_snapshot_blocking()).await
                        {
                            let _ = handle_for_events.emit("momount://state-changed", &snapshot);
                        }
                        tray::refresh_tray_menu(&handle_for_events, &state_for_events);
                    }
                });
            }

            // Probe rclone version, clean up stale temp installers, and start all enabled local shares in the background.
            {
                let state_for_boot = Arc::clone(&app_state);
                tauri::async_runtime::spawn(async move {
                    let _ = tokio::task::spawn_blocking(updater::cleanup_stale_installers).await;
                    state_for_boot.ensure_rclone_version_probed().await;
                    if !state_for_boot.is_quitting.load(Ordering::SeqCst) {
                        state_for_boot.share_manager.start_all_enabled().await;
                    }
                    state_for_boot.notify_state_changed();
                });
            }

            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let app = window.app_handle();
                let minimize_to_tray = app
                    .try_state::<Arc<AppState>>()
                    .map(|state| {
                        state
                            .config_store
                            .lock()
                            .unwrap_or_else(|p| p.into_inner())
                            .settings
                            .minimize_to_tray
                    })
                    .unwrap_or(true);

                api.prevent_close();
                if minimize_to_tray {
                    if let Some(win) = app.get_webview_window(window.label()) {
                        hide_main_window_to_tray(app, &win);
                    } else {
                        let _ = window.hide();
                        #[cfg(target_os = "macos")]
                        let _ = app.set_activation_policy(tauri::ActivationPolicy::Accessory);
                    }
                } else {
                    graceful_shutdown(app.clone());
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_app_state,
            commands::get_system_status,
            commands::install_winfsp,
            commands::list_local_drives,
            commands::list_free_drive_letters,
            commands::add_local_share,
            commands::update_local_share,
            commands::toggle_local_share,
            commands::remove_local_share,
            commands::refresh_discovery,
            commands::add_manual_peer,
            commands::remove_manual_peer,
            commands::mount_remote_share,
            commands::unmount_share,
            commands::reconnect_mount,
            commands::remove_saved_mount,
            commands::open_drive_in_explorer,
            commands::update_settings,
            commands::clear_vfs_cache,
            commands::open_firewall_helper,
            commands::check_for_updates,
            commands::download_and_install_update,
            commands::open_external_url,
            commands::sync_window_theme,
        ])
        .build(tauri::generate_context!())
        .expect("error while building MoMount application")
        .run(|app, event| {
            match event {
                tauri::RunEvent::ExitRequested { api, code, .. } => {
                    let state = app.state::<Arc<AppState>>();
                    if !state.is_quitting.load(Ordering::SeqCst) {
                        api.prevent_exit();
                        graceful_shutdown(app.clone());
                    } else if code.is_none() {
                        // A second Cmd+Q must not interrupt pending VFS writes.
                        api.prevent_exit();
                    }
                }
                #[cfg(target_os = "macos")]
                tauri::RunEvent::Reopen {
                    has_visible_windows,
                    ..
                } => {
                    if !has_visible_windows {
                        show_main_window(app);
                    }
                }
                _ => {}
            }
        });
}
