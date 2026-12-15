use std::sync::Arc;

use tauri::menu::{IsMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Wry};

use crate::models::{MountState, MountStatusView};
use crate::{graceful_shutdown, platform, show_main_window, AppState};

const TRAY_ID: &str = "main-tray";
const MENU_OPEN_APP: &str = "open_app";
const MENU_UNMOUNT_ALL: &str = "unmount_all";
const MENU_QUIT_APP: &str = "quit_app";
const MENU_MOUNT_OPEN_PREFIX: &str = "mount_open:";

/// Builds and registers the dynamic system tray icon and menu.
pub fn init_tray(app: &AppHandle, state: &Arc<AppState>) -> anyhow::Result<()> {
    let mounts = state.mount_manager.list_views();
    let running_shares = state.share_manager.running_count();
    let menu = build_tray_menu(app, &mounts, running_shares)?;

    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .menu(&menu)
        .tooltip(format_tooltip(&mounts, running_shares))
        .show_menu_on_left_click(cfg!(target_os = "macos"))
        .on_menu_event(|app, event| {
            let id = event.id().as_ref();
            if id == MENU_OPEN_APP {
                show_main_window(app);
            } else if id == MENU_UNMOUNT_ALL {
                if let Some(app_state) = app.try_state::<Arc<AppState>>() {
                    let mgr = Arc::clone(&app_state.mount_manager);
                    tauri::async_runtime::spawn(async move {
                        mgr.unmount_all().await;
                    });
                }
            } else if id == MENU_QUIT_APP {
                graceful_shutdown(app.clone());
            } else if let Some(mount_id) = id.strip_prefix(MENU_MOUNT_OPEN_PREFIX) {
                let state = app.state::<Arc<AppState>>();
                if let Some(mount) = state
                    .mount_manager
                    .list_views()
                    .into_iter()
                    .find(|m| m.mount_id == mount_id && m.state == MountState::Mounted)
                {
                    if let Err(err) = platform::open_in_explorer(mount.effective_mount_target()) {
                        tracing::warn!("tray open failed: {err}");
                    }
                }
            }
        })
        .on_tray_icon_event(|tray, event| match event {
            TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            }
            | TrayIconEvent::DoubleClick {
                button: MouseButton::Left,
                ..
            } if cfg!(target_os = "windows") => {
                show_main_window(tray.app_handle());
            }
            _ => {}
        });

    if let Some(icon) = app.default_window_icon().cloned() {
        builder = builder.icon_templated(icon);
    }

    builder.build(app)?;
    Ok(())
}

/// Rebuilds the system tray menu and tooltip from live mount and share state.
pub fn refresh_tray_menu(app: &AppHandle, state: &AppState) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    let mounts = state.mount_manager.list_views();
    let running_shares = state.share_manager.running_count();

    if let Ok(menu) = build_tray_menu(app, &mounts, running_shares) {
        let _ = tray.set_menu(Some(menu));
    }
    let _ = tray.set_tooltip(Some(format_tooltip(&mounts, running_shares)));
}

fn format_tooltip(mounts: &[MountStatusView], running_shares: usize) -> String {
    let mounted_count = mounts
        .iter()
        .filter(|m| m.state == MountState::Mounted)
        .count();
    format!("MoMount · 已挂载 {mounted_count} · 本机共享 {running_shares}")
}

fn build_tray_menu(
    app: &AppHandle,
    mounts: &[MountStatusView],
    running_shares: usize,
) -> tauri::Result<Menu<Wry>> {
    let open_item = MenuItem::with_id(app, MENU_OPEN_APP, "打开 MoMount", true, None::<&str>)?;
    let sep1 = PredefinedMenuItem::separator(app)?;

    let mut owned_mount_items: Vec<MenuItem<Wry>> = Vec::new();
    let mut has_active_or_pending = false;

    for m in mounts {
        let label = if cfg!(target_os = "macos") {
            m.share_name.clone()
        } else {
            format!("{}: {}", m.drive_letter, m.share_name)
        };
        match m.state {
            MountState::Mounted => {
                has_active_or_pending = true;
                owned_mount_items.push(MenuItem::with_id(
                    app,
                    format!("{MENU_MOUNT_OPEN_PREFIX}{}", m.mount_id),
                    format!("{label} (已挂载)"),
                    true,
                    None::<&str>,
                )?);
            }
            MountState::Connecting => {
                has_active_or_pending = true;
                owned_mount_items.push(MenuItem::with_id(
                    app,
                    format!("mount_status:{}", m.mount_id),
                    format!("{label} (连接中...)"),
                    false,
                    None::<&str>,
                )?);
            }
            MountState::UnmountingOffline => {
                has_active_or_pending = true;
                owned_mount_items.push(MenuItem::with_id(
                    app,
                    format!("mount_status:{}", m.mount_id),
                    format!("{label} (正在安全卸载)"),
                    false,
                    None::<&str>,
                )?);
            }
            MountState::Reconnecting => {
                has_active_or_pending = true;
                owned_mount_items.push(MenuItem::with_id(
                    app,
                    format!("mount_status:{}", m.mount_id),
                    format!("{label} (断网重连中)"),
                    false,
                    None::<&str>,
                )?);
            }
            MountState::AuthFailed => {
                owned_mount_items.push(MenuItem::with_id(
                    app,
                    format!("mount_status:{}", m.mount_id),
                    format!("{label} (密码已失效)"),
                    false,
                    None::<&str>,
                )?);
            }
            MountState::Disconnected => {}
        }
    }

    let empty_item = if owned_mount_items.is_empty() {
        Some(MenuItem::with_id(
            app,
            "no_mounts",
            "暂无活动挂载",
            false,
            None::<&str>,
        )?)
    } else {
        None
    };

    let unmount_all_item = MenuItem::with_id(
        app,
        MENU_UNMOUNT_ALL,
        "全部卸载",
        has_active_or_pending,
        None::<&str>,
    )?;

    let sep2 = PredefinedMenuItem::separator(app)?;
    let shares_item = MenuItem::with_id(
        app,
        "shares_count",
        format!("本机共享: {running_shares} 个运行中"),
        false,
        None::<&str>,
    )?;
    let sep3 = PredefinedMenuItem::separator(app)?;
    let quit_item = MenuItem::with_id(app, MENU_QUIT_APP, "退出 MoMount", true, None::<&str>)?;

    let mut refs: Vec<&dyn IsMenuItem<Wry>> = Vec::new();
    refs.push(&open_item);
    refs.push(&sep1);
    if let Some(ref empty) = empty_item {
        refs.push(empty);
    } else {
        for item in &owned_mount_items {
            refs.push(item);
        }
    }
    refs.push(&unmount_all_item);
    refs.push(&sep2);
    refs.push(&shares_item);
    refs.push(&sep3);
    refs.push(&quit_item);

    Menu::with_items(app, &refs)
}
