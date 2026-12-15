use std::collections::HashSet;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_autostart::ManagerExt;

use crate::config;
use crate::engine::rclone::RcloneEngine;
use crate::models::{
    AddShareInput, AppSettings, AppStateSnapshot, LocalDriveInfo, LocalShareView, MountShareInput,
    MountStatusView, PeerView, SystemStatus, UpdateCheckResult, UpdateProgress,
    UpdateSettingsInput, UpdateShareInput,
};
use crate::{platform, updater, AppState};

#[tauri::command]
pub async fn get_app_state(state: State<'_, Arc<AppState>>) -> Result<AppStateSnapshot, String> {
    state.ensure_rclone_version_probed().await;
    let st = Arc::clone(&state);
    tokio::task::spawn_blocking(move || st.build_snapshot_blocking())
        .await
        .map_err(|e| format!("failed to build app state snapshot: {e}"))
}

#[tauri::command]
pub async fn get_system_status(state: State<'_, Arc<AppState>>) -> Result<SystemStatus, String> {
    state.ensure_rclone_version_probed().await;
    let st = Arc::clone(&state);
    tokio::task::spawn_blocking(move || st.build_system_status_blocking())
        .await
        .map_err(|e| format!("failed to query system status: {e}"))
}

#[tauri::command]
pub async fn install_winfsp(app: AppHandle, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    let _guard = state.winfsp_install_lock.lock().await;
    let emit_app = app.clone();
    platform::download_and_install_winfsp(move |progress| {
        let _ = emit_app.emit("momount://winfsp-install-progress", &progress);
    })
    .await
    .map_err(|e| e.to_string())?;

    state.notify_state_changed();
    Ok(())
}

#[tauri::command]
pub async fn list_local_drives() -> Result<Vec<LocalDriveInfo>, String> {
    tokio::task::spawn_blocking(platform::list_local_drives)
        .await
        .map_err(|e| format!("failed to list local drives: {e}"))
}

#[tauri::command]
pub async fn list_free_drive_letters(
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<String>, String> {
    let claimed: HashSet<String> = state
        .mount_manager
        .claimed_drive_letters()
        .into_iter()
        .map(|s| s.to_ascii_uppercase())
        .collect();

    let letters = tokio::task::spawn_blocking(platform::list_free_drive_letters)
        .await
        .map_err(|e| format!("failed to list free drive letters: {e}"))?;

    Ok(letters
        .into_iter()
        .filter(|l| !claimed.contains(&l.to_ascii_uppercase()))
        .collect())
}

#[tauri::command]
pub async fn add_local_share(
    state: State<'_, Arc<AppState>>,
    input: AddShareInput,
) -> Result<LocalShareView, String> {
    state
        .share_manager
        .add_share(input)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn update_local_share(
    state: State<'_, Arc<AppState>>,
    input: UpdateShareInput,
) -> Result<LocalShareView, String> {
    state
        .share_manager
        .update_share(input)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn toggle_local_share(
    state: State<'_, Arc<AppState>>,
    share_id: String,
    enabled: bool,
) -> Result<LocalShareView, String> {
    state
        .share_manager
        .toggle_share(&share_id, enabled)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn remove_local_share(
    state: State<'_, Arc<AppState>>,
    share_id: String,
) -> Result<(), String> {
    state
        .share_manager
        .remove_share(&share_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn refresh_discovery(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    state.discovery.trigger_probe();
    Ok(())
}

#[tauri::command]
pub async fn add_manual_peer(
    state: State<'_, Arc<AppState>>,
    host: String,
    port: Option<u16>,
) -> Result<PeerView, String> {
    state
        .discovery
        .add_manual_peer(host, port)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn remove_manual_peer(
    state: State<'_, Arc<AppState>>,
    device_id: String,
) -> Result<(), String> {
    state
        .discovery
        .remove_manual_peer(&device_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn mount_remote_share(
    state: State<'_, Arc<AppState>>,
    input: MountShareInput,
) -> Result<MountStatusView, String> {
    state
        .mount_manager
        .mount_share(input)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn unmount_share(
    state: State<'_, Arc<AppState>>,
    mount_id: String,
) -> Result<(), String> {
    state
        .mount_manager
        .unmount_share(&mount_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn reconnect_mount(
    state: State<'_, Arc<AppState>>,
    mount_id: String,
    password: Option<String>,
) -> Result<MountStatusView, String> {
    state
        .mount_manager
        .reconnect_mount(&mount_id, password)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn remove_saved_mount(
    state: State<'_, Arc<AppState>>,
    mount_id: String,
) -> Result<(), String> {
    state
        .mount_manager
        .remove_saved_mount(&mount_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn open_drive_in_explorer(drive_letter: String) -> Result<(), String> {
    platform::open_in_explorer(&drive_letter).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn update_settings(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    input: UpdateSettingsInput,
) -> Result<AppSettings, String> {
    if let Some(autostart_enabled) = input.autostart {
        let autolaunch = app.autolaunch();
        if autostart_enabled {
            autolaunch
                .enable()
                .map_err(|e| format!("启用开机自启失败: {e}"))?;
        } else {
            autolaunch
                .disable()
                .map_err(|e| format!("关闭开机自启失败: {e}"))?;
        }
    }

    let mut name_changed = false;
    let updated = {
        let mut cfg = state
            .config_store
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        if let Some(name) = input.device_name {
            let trimmed = name.trim();
            if trimmed.is_empty() {
                return Err("设备名称不能为空".to_string());
            }
            if cfg.settings.device_name != trimmed {
                cfg.settings.device_name = trimmed.to_string();
                name_changed = true;
            }
        }
        if let Some(autostart) = input.autostart {
            cfg.settings.autostart = autostart;
        }
        if let Some(minimize_to_tray) = input.minimize_to_tray {
            cfg.settings.minimize_to_tray = minimize_to_tray;
        }
        if let Some(auto_check_updates) = input.auto_check_updates {
            cfg.settings.auto_check_updates = auto_check_updates;
        }
        if let Some(theme) = input.theme {
            cfg.settings.theme = theme;
        }
        if let Some(lang) = input.language {
            let trimmed = lang.trim();
            if !trimmed.is_empty() {
                cfg.settings.language = trimmed.to_string();
            }
        }

        config::save_config(&cfg).map_err(|e| e.to_string())?;
        cfg.settings.clone()
    };

    if name_changed {
        state.discovery.trigger_probe();
    }
    state.notify_state_changed();
    Ok(updated)
}

#[tauri::command]
pub async fn clear_vfs_cache(state: State<'_, Arc<AppState>>) -> Result<u64, String> {
    let freed = tokio::task::spawn_blocking(|| {
        platform::clear_dir_contents(&config::vfs_cache_root())
    })
    .await
    .map_err(|e| format!("failed to clear VFS cache: {e}"))?;

    state.notify_state_changed();
    Ok(freed)
}

#[tauri::command]
pub async fn open_firewall_helper(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    let rclone_path = state
        .rclone_engine
        .as_ref()
        .map(|e| e.rclone_path().to_path_buf())
        .or_else(RcloneEngine::resolve_rclone_path)
        .ok_or_else(|| "未找到 rclone.exe，无法配置防火墙规则".to_string())?;

    tokio::task::spawn_blocking(move || platform::add_firewall_rules(&rclone_path))
        .await
        .map_err(|e| format!("failed to run firewall helper: {e}"))?
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn check_for_updates(app: AppHandle) -> Result<UpdateCheckResult, String> {
    let current_version = app.package_info().version.to_string();
    updater::check_for_updates(&current_version)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn download_and_install_update(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    update: UpdateCheckResult,
) -> Result<(), String> {
    let _guard = state.update_lock.lock().await;
    let emit_app = app.clone();

    let installer_path = match updater::download_update_installer(&update, move |progress| {
        let _ = emit_app.emit("momount://update-progress", &progress);
    })
    .await
    {
        Ok(path) => path,
        Err(err) => {
            let _ = app.emit(
                "momount://update-progress",
                &UpdateProgress {
                    stage: "error".to_string(),
                    percent: 0,
                    downloaded_bytes: 0,
                    total_bytes: 0,
                    message: err.to_string(),
                },
            );
            return Err(err.to_string());
        }
    };

    let current_exe = std::env::current_exe()
        .map_err(|e| format!("无法获取当前程序路径: {e}"))?;
    let current_pid = std::process::id();

    state.is_quitting.store(true, Ordering::SeqCst);
    state.mount_manager.stop_all_mounts().await;
    state.share_manager.stop_all().await;

    if let Err(err) = updater::launch_installer(&installer_path, current_pid, &current_exe) {
        state.is_quitting.store(false, Ordering::SeqCst);
        let _ = tokio::fs::remove_file(&installer_path).await;
        return Err(err.to_string());
    }

    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
    }

    let exit_app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        exit_app.exit(0);
    });

    Ok(())
}

#[tauri::command]
pub async fn open_external_url(url: String) -> Result<(), String> {
    platform::open_external_url(&url).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn sync_window_theme(window: tauri::WebviewWindow, dark: bool) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let _ = (window, dark);
    #[cfg(target_os = "windows")]
    if let Ok(hwnd) = window.hwnd() {
        platform::apply_immersive_dark_mode(hwnd.0, dark);
        platform::apply_rounded_window_corners(hwnd.0);
    }
    Ok(())
}
