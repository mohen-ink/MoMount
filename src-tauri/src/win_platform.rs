use std::collections::BTreeSet;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::Context;
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use get_if_addrs::{get_if_addrs, IfAddr};
use serde_json::Value;
use tokio::io::AsyncWriteExt;
use uuid::Uuid;
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, HANDLE, HWND};
use windows_sys::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND,
};
use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE,
    KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY, REG_EXPAND_SZ, REG_SZ,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, CREATE_NO_WINDOW, PROCESS_SET_QUOTA, PROCESS_TERMINATE,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::models::{LocalDriveInfo, WinFspInstallProgress};

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;

const WINFSP_LATEST_API_URL: &str = "https://api.github.com/repos/winfsp/winfsp/releases/latest";
const WINFSP_FALLBACK_MSI_URL: &str =
    "https://github.com/winfsp/winfsp/releases/download/v2.0/winfsp-2.0.23075.msi";

/// RAII wrapper around a Win32 Job Object configured with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`.
///
/// Any child process assigned to this guard is automatically terminated by Windows if the main
/// MoMount process exits or crashes.
pub struct JobObjectGuard {
    handle: HANDLE,
}

// SAFETY: Win32 kernel Job Object handles are thread-safe to share and use across threads.
unsafe impl Send for JobObjectGuard {}
// SAFETY: `AssignProcessToJobObject` is safe to invoke concurrently on a valid Job Object handle.
unsafe impl Sync for JobObjectGuard {}

impl JobObjectGuard {
    /// Creates a new anonymous Win32 Job Object with kill-on-close semantics.
    pub fn new() -> anyhow::Result<Self> {
        // SAFETY: Passing null pointers creates an unnamed job object with default security.
        let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if handle.is_null() {
            return Err(std::io::Error::last_os_error()).context("CreateJobObjectW failed");
        }
        let guard = Self { handle };

        // SAFETY: Zero-initializing POD struct before setting `LimitFlags`.
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;

        // SAFETY: `guard.handle` is valid and `info` matches `JobObjectExtendedLimitInformation`.
        let ok = unsafe {
            SetInformationJobObject(
                guard.handle,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                u32::try_from(std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>())
                    .expect("JOBOBJECT_EXTENDED_LIMIT_INFORMATION size fits u32"),
            )
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error()).context("SetInformationJobObject failed");
        }

        Ok(guard)
    }

    /// Assigns an already-spawned `std::process::Child` process to this Job Object.
    pub fn assign_child(&self, child: &std::process::Child) -> anyhow::Result<()> {
        let proc_handle = child.as_raw_handle() as HANDLE;
        // SAFETY: `self.handle` is a valid job object and `proc_handle` is a live child handle.
        let ok = unsafe { AssignProcessToJobObject(self.handle, proc_handle) };
        if ok == 0 {
            return Err(std::io::Error::last_os_error())
                .context("AssignProcessToJobObject(child) failed");
        }
        Ok(())
    }

    /// Opens a process by PID and assigns it to this Job Object.
    pub fn assign_pid(&self, pid: u32) -> anyhow::Result<()> {
        // SAFETY: Opening process handle for job assignment and closing it before returning.
        let proc_handle = unsafe { OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid) };
        if proc_handle.is_null() {
            return Err(std::io::Error::last_os_error())
                .with_context(|| format!("OpenProcess({pid}) failed"));
        }
        // SAFETY: `self.handle` and `proc_handle` are valid handles.
        let ok = unsafe { AssignProcessToJobObject(self.handle, proc_handle) };
        let err = if ok == 0 {
            Some(std::io::Error::last_os_error())
        } else {
            None
        };
        // SAFETY: `proc_handle` was opened above and is no longer needed.
        unsafe {
            CloseHandle(proc_handle);
        }
        if let Some(err) = err {
            return Err(err).with_context(|| format!("AssignProcessToJobObject({pid}) failed"));
        }
        Ok(())
    }
}

impl Drop for JobObjectGuard {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            // SAFETY: `self.handle` is uniquely owned by this guard and closed once on drop.
            unsafe {
                CloseHandle(self.handle);
            }
        }
    }
}

struct RegKeyGuard(HKEY);

impl Drop for RegKeyGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` was opened via `RegOpenKeyExW`.
            unsafe {
                RegCloseKey(self.0);
            }
        }
    }
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn wide_buf_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

fn read_reg_string(subkey: &str, value_name: &str, sam_extra: u32) -> Option<String> {
    let subkey_w = to_wide_null(subkey);
    let value_w = to_wide_null(value_name);
    let mut hkey: HKEY = std::ptr::null_mut();

    // SAFETY: Opening HKLM registry subkey read-only.
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            subkey_w.as_ptr(),
            0,
            KEY_READ | sam_extra,
            &mut hkey,
        )
    };
    if status != ERROR_SUCCESS || hkey.is_null() {
        return None;
    }
    let _guard = RegKeyGuard(hkey);

    let mut reg_type = 0u32;
    let mut byte_len = 0u32;
    // SAFETY: Querying required buffer length for registry string value.
    let status = unsafe {
        RegQueryValueExW(
            hkey,
            value_w.as_ptr(),
            std::ptr::null(),
            &mut reg_type,
            std::ptr::null_mut(),
            &mut byte_len,
        )
    };
    if status != ERROR_SUCCESS || byte_len == 0 || (reg_type != REG_SZ && reg_type != REG_EXPAND_SZ) {
        return None;
    }

    let word_len = (byte_len as usize).div_ceil(2);
    let mut buf = vec![0u16; word_len];
    // SAFETY: `buf` has at least `byte_len` bytes of capacity.
    let status = unsafe {
        RegQueryValueExW(
            hkey,
            value_w.as_ptr(),
            std::ptr::null(),
            &mut reg_type,
            buf.as_mut_ptr().cast(),
            &mut byte_len,
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }

    let parsed = wide_buf_to_string(&buf).trim().to_string();
    if parsed.is_empty() {
        None
    } else {
        Some(parsed)
    }
}

fn find_winfsp_uninstall_version(uninstall_subkey: &str, sam_extra: u32) -> Option<String> {
    let subkey_w = to_wide_null(uninstall_subkey);
    let mut hkey: HKEY = std::ptr::null_mut();
    // SAFETY: Enumerating HKLM Uninstall subkeys read-only.
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            subkey_w.as_ptr(),
            0,
            KEY_READ | sam_extra,
            &mut hkey,
        )
    };
    if status != ERROR_SUCCESS || hkey.is_null() {
        return None;
    }
    let _guard = RegKeyGuard(hkey);

    let mut index = 0u32;
    loop {
        let mut name_buf = [0u16; 256];
        let mut name_len = name_buf.len() as u32;
        // SAFETY: `name_buf` is large enough for registry subkey names and `name_len` is reset each iteration.
        let status = unsafe {
            RegEnumKeyExW(
                hkey,
                index,
                name_buf.as_mut_ptr(),
                &mut name_len,
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if status == ERROR_NO_MORE_ITEMS {
            break;
        }
        if status == ERROR_SUCCESS {
            let child_name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            let full_subkey = format!("{uninstall_subkey}\\{child_name}");
            if let Some(display_name) = read_reg_string(&full_subkey, "DisplayName", sam_extra) {
                if display_name.to_ascii_lowercase().contains("winfsp") {
                    if let Some(version) =
                        read_reg_string(&full_subkey, "DisplayVersion", sam_extra)
                    {
                        return Some(version);
                    }
                }
            }
        }
        index += 1;
    }
    None
}

/// Detects whether WinFsp is installed by checking WinFsp registry keys and `winfsp-x64.dll`.
pub fn detect_winfsp() -> (bool, Option<String>) {
    let reg_candidates = [
        (r"SOFTWARE\WOW6432Node\WinFsp", 0u32),
        (r"SOFTWARE\WinFsp", KEY_WOW64_32KEY),
        (r"SOFTWARE\WinFsp", KEY_WOW64_64KEY),
        (r"SOFTWARE\WinFsp", 0u32),
    ];

    let mut install_dirs: Vec<PathBuf> = Vec::new();
    let mut version: Option<String> = None;

    for (key, sam) in reg_candidates {
        if let Some(dir) = read_reg_string(key, "InstallDir", sam) {
            let pb = PathBuf::from(dir);
            if !install_dirs.contains(&pb) {
                install_dirs.push(pb);
            }
        }
        if version.is_none() {
            version = read_reg_string(key, "Version", sam);
        }
    }

    for fallback in [
        r"C:\Program Files (x86)\WinFsp",
        r"C:\Program Files\WinFsp",
    ] {
        let pb = PathBuf::from(fallback);
        if !install_dirs.contains(&pb) {
            install_dirs.push(pb);
        }
    }

    let dll_found = install_dirs
        .iter()
        .any(|dir| dir.join("bin").join("winfsp-x64.dll").is_file());

    if !dll_found {
        return (false, None);
    }

    if version.is_none() {
        version = find_winfsp_uninstall_version(
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
            0,
        )
        .or_else(|| {
            find_winfsp_uninstall_version(
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
                KEY_WOW64_32KEY,
            )
        })
        .or_else(|| {
            find_winfsp_uninstall_version(
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
                KEY_WOW64_64KEY,
            )
        });
    }

    (true, version)
}

/// Resolves a bundled offline `winfsp.msi` installer if present next to the executable or in dev resources.
pub fn resolve_bundled_winfsp_msi() -> Option<PathBuf> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    let manifest_dir = option_env!("CARGO_MANIFEST_DIR").map(Path::new);
    let cwd = std::env::current_dir().ok();
    resolve_bundled_winfsp_msi_from(exe_dir.as_deref(), manifest_dir, cwd.as_deref())
}

fn resolve_bundled_winfsp_msi_from(
    exe_dir: Option<&Path>,
    manifest_dir: Option<&Path>,
    cwd: Option<&Path>,
) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(dir) = exe_dir {
        candidates.push(dir.join("resources").join("winfsp.msi"));
        candidates.push(dir.join("winfsp.msi"));
    }
    if let Some(dir) = manifest_dir {
        candidates.push(dir.join("resources").join("winfsp.msi"));
    }
    if let Some(dir) = cwd {
        candidates.push(dir.join("src-tauri").join("resources").join("winfsp.msi"));
        candidates.push(dir.join("resources").join("winfsp.msi"));
    }
    candidates.into_iter().find(|p| p.is_file())
}

async fn resolve_winfsp_msi_url(client: &reqwest::Client) -> String {
    let resp = match client
        .get(WINFSP_LATEST_API_URL)
        .timeout(Duration::from_secs(10))
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r,
        Ok(r) => {
            tracing::warn!(
                "GitHub releases API returned status {}, using fallback WinFsp MSI URL",
                r.status()
            );
            return WINFSP_FALLBACK_MSI_URL.to_string();
        }
        Err(err) => {
            tracing::warn!(
                "GitHub releases API request failed ({err}), using fallback WinFsp MSI URL"
            );
            return WINFSP_FALLBACK_MSI_URL.to_string();
        }
    };

    let Ok(json) = resp.json::<Value>().await else {
        return WINFSP_FALLBACK_MSI_URL.to_string();
    };

    if let Some(assets) = json.get("assets").and_then(|v| v.as_array()) {
        for asset in assets {
            let name = asset.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let url = asset
                .get("browser_download_url")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if name.to_ascii_lowercase().ends_with(".msi") && !url.is_empty() {
                return url.to_string();
            }
        }
    }

    WINFSP_FALLBACK_MSI_URL.to_string()
}

pub(crate) fn encode_ps_utf16le(script: &str) -> String {
    let utf16_bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    STANDARD.encode(utf16_bytes)
}

async fn download_winfsp_msi_to_temp<F>(emit: &F) -> anyhow::Result<PathBuf>
where
    F: Fn(&str, u8, String),
{
    emit(
        "downloading",
        2,
        "正在获取 WinFsp 最新安装包信息...".to_string(),
    );

    let client = reqwest::Client::builder()
        .user_agent("MoMount/1.0")
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(180))
        .build()
        .context("failed to build HTTP client")?;

    let msi_url = resolve_winfsp_msi_url(&client).await;
    tracing::info!("downloading WinFsp MSI from {msi_url}");

    let mut resp = client
        .get(&msi_url)
        .send()
        .await
        .context("failed to download WinFsp MSI")?;
    if !resp.status().is_success() {
        anyhow::bail!("WinFsp MSI download returned HTTP {}", resp.status());
    }

    let total_len = resp.content_length();
    let msi_path = std::env::temp_dir().join(format!("momount-winfsp-{}.msi", Uuid::new_v4()));

    {
        let mut file = tokio::fs::File::create(&msi_path)
            .await
            .with_context(|| format!("failed to create temp MSI at {}", msi_path.display()))?;
        let mut downloaded: u64 = 0;
        let mut last_pct: u8 = 5;
        emit("downloading", last_pct, "正在下载 WinFsp 安装包...".to_string());

        while let Some(chunk) = resp
            .chunk()
            .await
            .context("failed while streaming WinFsp MSI")?
        {
            file.write_all(&chunk)
                .await
                .context("failed to write WinFsp MSI chunk")?;
            downloaded += chunk.len() as u64;

            let pct = match total_len {
                Some(total) if total > 0 => {
                    let ratio = (downloaded.saturating_mul(75) / total) as u8;
                    5u8.saturating_add(ratio).min(80)
                }
                _ => last_pct.saturating_add(1).min(75),
            };
            if pct > last_pct {
                last_pct = pct;
                emit(
                    "downloading",
                    pct,
                    format!(
                        "正在下载 WinFsp 安装包 ({:.1} MB)...",
                        downloaded as f64 / (1024.0 * 1024.0)
                    ),
                );
            }
        }
        file.flush().await.context("failed to flush WinFsp MSI")?;
    }

    emit(
        "installing",
        85,
        "请在系统弹窗中确认管理员权限以完成 WinFsp 安装...".to_string(),
    );
    Ok(msi_path)
}

/// Installs WinFsp using the bundled offline MSI when available, falling back to GitHub download.
pub async fn download_and_install_winfsp<F>(on_progress: F) -> anyhow::Result<()>
where
    F: Fn(WinFspInstallProgress) + Send + Sync,
{
    let emit = |stage: &str, progress: u8, message: String| {
        on_progress(WinFspInstallProgress {
            stage: stage.to_string(),
            progress,
            message,
        });
    };

    let result: anyhow::Result<()> = async {
        let (msi_path, cleanup_temp) = match resolve_bundled_winfsp_msi() {
            Some(bundled_path) => {
                tracing::info!("installing WinFsp from bundled MSI: {}", bundled_path.display());
                emit(
                    "installing",
                    60,
                    "正在启动内置 WinFsp 离线安装程序...".to_string(),
                );
                (bundled_path, false)
            }
            None => (download_winfsp_msi_to_temp(&emit).await?, true),
        };

        let escaped_msi = msi_path.to_string_lossy().replace('\'', "''");
        let ps_script = format!(
            "$p = Start-Process -FilePath 'msiexec.exe' -ArgumentList '/i \"{escaped_msi}\" /passive /norestart' -Verb RunAs -Wait -PassThru; exit $p.ExitCode"
        );
        let encoded_cmd = encode_ps_utf16le(&ps_script);

        let status = tokio::process::Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-EncodedCommand",
                &encoded_cmd,
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .await
            .context("failed to launch elevated WinFsp installer")?;

        if cleanup_temp {
            let _ = tokio::fs::remove_file(&msi_path).await;
        }

        let code = status.code().unwrap_or(-1);
        if code != 0 && code != 3010 {
            anyhow::bail!("WinFsp 安装未完成（退出码 {code}）");
        }

        let (installed, ver) = detect_winfsp();
        if !installed {
            anyhow::bail!("安装程序已退出，但未检测到 winfsp-x64.dll");
        }

        let ver_text = ver.map(|v| format!(" ({v})")).unwrap_or_default();
        emit("done", 100, format!("WinFsp{ver_text} 安装成功"));
        Ok(())
    }
    .await;

    if let Err(ref err) = result {
        emit("error", 0, err.to_string());
    }
    result
}

/// Lists all currently attached fixed and removable Windows drives (`A` through `Z`).
pub fn list_local_drives() -> Vec<LocalDriveInfo> {
    // SAFETY: `GetLogicalDrives` takes no arguments and returns a bitmask of drives A-Z.
    let mask = unsafe { GetLogicalDrives() };
    let mut drives = Vec::new();

    for idx in 0u8..26u8 {
        if (mask & (1u32 << idx)) == 0 {
            continue;
        }
        let ch = (b'A' + idx) as char;
        let path = format!("{ch}:\\");
        let root_w = to_wide_null(&path);

        // SAFETY: `root_w` is a NUL-terminated drive root string (`X:\`).
        let drive_kind = unsafe { GetDriveTypeW(root_w.as_ptr()) };
        let drive_type = match drive_kind {
            DRIVE_FIXED => "fixed",
            DRIVE_REMOVABLE => "removable",
            _ => continue,
        };

        let mut vol_buf = [0u16; 261];
        // SAFETY: `vol_buf` receives the NUL-terminated volume label if present.
        let vol_ok = unsafe {
            GetVolumeInformationW(
                root_w.as_ptr(),
                vol_buf.as_mut_ptr(),
                vol_buf.len() as u32,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
            )
        };
        let label = if vol_ok != 0 {
            wide_buf_to_string(&vol_buf)
        } else {
            String::new()
        };

        let mut free_avail = 0u64;
        let mut total_bytes = 0u64;
        // SAFETY: Querying available and total bytes for `root_w`.
        let space_ok = unsafe {
            GetDiskFreeSpaceExW(
                root_w.as_ptr(),
                &mut free_avail,
                &mut total_bytes,
                std::ptr::null_mut(),
            )
        };
        if space_ok == 0 {
            free_avail = 0;
            total_bytes = 0;
        }

        drives.push(LocalDriveInfo {
            letter: ch.to_string(),
            path,
            label,
            total_bytes,
            free_bytes: free_avail,
            drive_type: drive_type.to_string(),
        });
    }

    drives
}

/// Extracts a normalized single uppercase ASCII drive letter (`A`..=`Z`) from formats like `"Z"`, `"z:"`, or `"Z:\\"`.
pub fn parse_drive_letter(raw: &str) -> Option<char> {
    let trimmed = raw.trim().trim_end_matches(['\\', '/']).trim_end_matches(':');
    let mut chars = trimmed.chars();
    let ch = chars.next()?;
    if chars.next().is_some() || !ch.is_ascii_alphabetic() {
        return None;
    }
    Some(ch.to_ascii_uppercase())
}

/// Checks whether a Windows drive letter is currently occupied or invalid.
pub fn is_drive_letter_in_use(letter: &str) -> bool {
    let Some(ch) = parse_drive_letter(letter) else {
        return true;
    };
    let idx = (ch as u8) - b'A';
    // SAFETY: `GetLogicalDrives` returns a bitmask for drives A-Z.
    let mask = unsafe { GetLogicalDrives() };
    if (mask & (1u32 << idx)) != 0 {
        return true;
    }
    Path::new(&format!("{ch}:\\")).exists()
}

/// Returns unused Windows drive letters prioritized from `Z` down to `E`, as single uppercase letters.
pub fn list_free_drive_letters() -> Vec<String> {
    // SAFETY: `GetLogicalDrives` returns a bitmask for drives A-Z.
    let mask = unsafe { GetLogicalDrives() };
    ('E'..='Z')
        .rev()
        .filter(|&ch| {
            let idx = (ch as u8) - b'A';
            (mask & (1u32 << idx)) == 0 && !Path::new(&format!("{ch}:\\")).exists()
        })
        .map(|ch| ch.to_string())
        .collect()
}

/// Normalizes a local Windows share path so drive roots become `D:/` and subdirectories use forward slashes without a trailing slash.
pub fn normalize_share_path(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('"').trim();
    if trimmed.is_empty() {
        return String::new();
    }

    let mut slash = trimmed.replace('\\', "/");
    let bytes = slash.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let drive = (bytes[0] as char).to_ascii_uppercase();
        let rest = &slash[2..];
        let rest_trimmed = rest.trim_matches('/');
        if rest_trimmed.is_empty() {
            return format!("{drive}:/");
        }
        slash = format!("{drive}:/{rest_trimmed}");
        return slash;
    }

    if slash == "/" {
        return slash;
    }
    slash.trim_end_matches('/').to_string()
}

/// Opens the mounted drive root (`<LETTER>:\`) in Windows Explorer without flashing a console window.
pub fn open_in_explorer(drive_letter: &str) -> anyhow::Result<()> {
    let ch = parse_drive_letter(drive_letter)
        .with_context(|| format!("invalid drive letter: {drive_letter}"))?;
    let target = format!("{ch}:\\");
    std::process::Command::new("explorer.exe")
        .arg(&target)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .with_context(|| format!("failed to launch explorer.exe for {target}"))?;
    Ok(())
}

/// Computes total size in bytes of all regular files under `path` without following symlinks.
pub fn compute_dir_size(path: &Path) -> u64 {
    if !path.exists() {
        return 0;
    }
    let mut total = 0u64;
    let mut stack = vec![path.to_path_buf()];

    while let Some(current) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
                continue;
            };
            let file_type = meta.file_type();
            if file_type.is_symlink() {
                continue;
            }
            if file_type.is_file() {
                total = total.saturating_add(meta.len());
            } else if file_type.is_dir() {
                stack.push(entry.path());
            }
        }
    }

    total
}

/// Removes contents inside `path` (preserving `path` itself), skipping locked entries and returning bytes freed.
pub fn clear_dir_contents(path: &Path) -> u64 {
    if !path.is_dir() {
        return 0;
    }
    clear_dir_recursive(path, false)
}

fn clear_dir_recursive(dir: &Path, remove_self: bool) -> u64 {
    let mut freed = 0u64;
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };

    for entry in entries.flatten() {
        let entry_path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&entry_path) else {
            continue;
        };
        let ft = meta.file_type();
        if ft.is_symlink() {
            let _ = std::fs::remove_file(&entry_path).or_else(|_| std::fs::remove_dir(&entry_path));
        } else if ft.is_dir() {
            freed = freed.saturating_add(clear_dir_recursive(&entry_path, true));
        } else if ft.is_file() {
            let len = meta.len();
            if std::fs::remove_file(&entry_path).is_ok() {
                freed = freed.saturating_add(len);
            }
        }
    }

    if remove_self {
        let _ = std::fs::remove_dir(dir);
    }
    freed
}

/// Returns unique non-loopback, non-link-local local IPv4 addresses.
pub fn get_local_ipv4s() -> Vec<String> {
    let Ok(ifaces) = get_if_addrs() else {
        return Vec::new();
    };

    let mut ips = BTreeSet::new();
    for iface in ifaces {
        if let IfAddr::V4(v4) = iface.addr {
            let ip = v4.ip;
            if !ip.is_loopback() && !ip.is_link_local() && !ip.is_unspecified() {
                ips.insert(ip.to_string());
            }
        }
    }
    ips.into_iter().collect()
}

/// Launches an elevated PowerShell process to configure Windows Defender Firewall rules for MoMount and rclone.
pub fn add_firewall_rules(rclone_path: &Path) -> anyhow::Result<()> {
    let rclone_escaped = rclone_path.to_string_lossy().replace('\'', "''");
    let inner_script = format!(
        "netsh advfirewall firewall delete rule name='MoMount Discovery UDP 45820' | Out-Null; \
         netsh advfirewall firewall add rule name='MoMount Discovery UDP 45820' dir=in action=allow protocol=UDP localport=45820 | Out-Null; \
         netsh advfirewall firewall delete rule name='MoMount Control TCP 45821' | Out-Null; \
         netsh advfirewall firewall add rule name='MoMount Control TCP 45821' dir=in action=allow protocol=TCP localport=45821 | Out-Null; \
         netsh advfirewall firewall delete rule name='MoMount Rclone SFTP' | Out-Null; \
         netsh advfirewall firewall add rule name='MoMount Rclone SFTP' dir=in action=allow program='{rclone_escaped}' | Out-Null"
    );

    let encoded_cmd = encode_ps_utf16le(&inner_script);

    let outer_cmd = format!(
        "$p = Start-Process -FilePath 'powershell.exe' -ArgumentList @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-WindowStyle', 'Hidden', '-EncodedCommand', '{encoded_cmd}') -Verb RunAs -Wait -PassThru; exit $p.ExitCode"
    );

    let status = std::process::Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            &outer_cmd,
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .context("failed to launch elevated firewall configuration")?;

    if !status.success() {
        anyhow::bail!(
            "防火墙规则配置未完成（退出码 {}）",
            status.code().unwrap_or(-1)
        );
    }

    Ok(())
}

/// Applies native Windows 11 DWM rounded corners (`DWMWCP_ROUND`) to a borderless window.
/// Safely ignored on older Windows 10 builds where the attribute is unsupported.
pub fn apply_rounded_window_corners(hwnd: *mut core::ffi::c_void) {
    if hwnd.is_null() {
        return;
    }
    let preference: u32 = DWMWCP_ROUND as u32;
    // SAFETY: `hwnd` is a valid Win32 window handle and `preference` is a 4-byte `DWM_WINDOW_CORNER_PREFERENCE`.
    let hr = unsafe {
        DwmSetWindowAttribute(
            hwnd as HWND,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            (&raw const preference).cast(),
            std::mem::size_of::<u32>() as u32,
        )
    };
    if hr != 0 {
        tracing::debug!("DwmSetWindowAttribute(DWMWCP_ROUND) returned HRESULT 0x{hr:08x}");
    }
}

/// Syncs DWM immersive dark mode border tinting for the native window frame.
pub fn apply_immersive_dark_mode(hwnd: *mut core::ffi::c_void, dark: bool) {
    if hwnd.is_null() {
        return;
    }
    let enabled: i32 = if dark { 1 } else { 0 };
    // SAFETY: `hwnd` is a valid Win32 window handle and `enabled` is a 4-byte `BOOL`.
    let _ = unsafe {
        DwmSetWindowAttribute(
            hwnd as HWND,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&raw const enabled).cast(),
            std::mem::size_of::<i32>() as u32,
        )
    };
}

/// Opens an approved GitHub URL in the user's default Windows browser.
pub fn open_external_url(url: &str) -> anyhow::Result<()> {
    let trimmed = url.trim();
    if !trimmed.starts_with("https://github.com/mohen-ink/MoMount") {
        anyhow::bail!("unsupported external URL: {trimmed}");
    }
    let verb_w = to_wide_null("open");
    let url_w = to_wide_null(trimmed);
    // SAFETY: `ShellExecuteW` receives valid NUL-terminated UTF-16 strings.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb_w.as_ptr(),
            url_w.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if (result as isize) <= 32 {
        anyhow::bail!("ShellExecuteW failed with code {}", result as isize);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_share_path_handles_drive_roots_and_subdirs() {
        assert_eq!(normalize_share_path("D:"), "D:/");
        assert_eq!(normalize_share_path("d:"), "D:/");
        assert_eq!(normalize_share_path(r"D:\"), "D:/");
        assert_eq!(normalize_share_path("D:/"), "D:/");
        assert_eq!(normalize_share_path(r"  D:\Movies\  "), "D:/Movies");
        assert_eq!(normalize_share_path(r"e:\Archive\2025\"), "E:/Archive/2025");
    }

    #[test]
    fn list_free_drive_letters_returns_valid_descending_letters() {
        let free = list_free_drive_letters();
        assert!(!free.is_empty(), "expected at least one free drive letter");
        for letter in &free {
            assert_eq!(letter.len(), 1);
            let ch = letter.chars().next().unwrap();
            assert!(('E'..='Z').contains(&ch));
            assert!(!is_drive_letter_in_use(letter));
        }
        // Verify strictly descending order Z -> E.
        let chars: Vec<char> = free.iter().map(|s| s.chars().next().unwrap()).collect();
        for pair in chars.windows(2) {
            assert!(pair[0] > pair[1]);
        }
    }

    #[test]
    fn resolve_bundled_winfsp_msi_respects_priority_and_dev_fallbacks() {
        let root = std::env::temp_dir().join(format!("momount_msi_res_{}", Uuid::new_v4()));
        let exe_dir = root.join("exe");
        let exe_res = exe_dir.join("resources");
        let manifest_dir = root.join("manifest");
        let manifest_res = manifest_dir.join("resources");
        let cwd_dir = root.join("cwd");
        let cwd_src_res = cwd_dir.join("src-tauri").join("resources");
        let cwd_res = cwd_dir.join("resources");

        for dir in [&exe_res, &manifest_res, &cwd_src_res, &cwd_res] {
            std::fs::create_dir_all(dir).expect("create test resource dir");
        }

        assert!(
            resolve_bundled_winfsp_msi_from(Some(&exe_dir), Some(&manifest_dir), Some(&cwd_dir))
                .is_none()
        );

        let cwd_plain_msi = cwd_res.join("winfsp.msi");
        std::fs::write(&cwd_plain_msi, b"msi").unwrap();
        assert_eq!(
            resolve_bundled_winfsp_msi_from(Some(&exe_dir), Some(&manifest_dir), Some(&cwd_dir)),
            Some(cwd_plain_msi)
        );

        let cwd_src_msi = cwd_src_res.join("winfsp.msi");
        std::fs::write(&cwd_src_msi, b"msi").unwrap();
        assert_eq!(
            resolve_bundled_winfsp_msi_from(Some(&exe_dir), Some(&manifest_dir), Some(&cwd_dir)),
            Some(cwd_src_msi)
        );

        let manifest_msi = manifest_res.join("winfsp.msi");
        std::fs::write(&manifest_msi, b"msi").unwrap();
        assert_eq!(
            resolve_bundled_winfsp_msi_from(Some(&exe_dir), Some(&manifest_dir), Some(&cwd_dir)),
            Some(manifest_msi)
        );

        let exe_direct_msi = exe_dir.join("winfsp.msi");
        std::fs::write(&exe_direct_msi, b"msi").unwrap();
        assert_eq!(
            resolve_bundled_winfsp_msi_from(Some(&exe_dir), Some(&manifest_dir), Some(&cwd_dir)),
            Some(exe_direct_msi)
        );

        let exe_res_msi = exe_res.join("winfsp.msi");
        std::fs::write(&exe_res_msi, b"msi").unwrap();
        assert_eq!(
            resolve_bundled_winfsp_msi_from(Some(&exe_dir), Some(&manifest_dir), Some(&cwd_dir)),
            Some(exe_res_msi)
        );

        let _ = std::fs::remove_dir_all(&root);
    }
}
