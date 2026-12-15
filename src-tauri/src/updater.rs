use std::cmp::Ordering;
#[cfg(target_os = "windows")]
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use anyhow::Context;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use uuid::Uuid;
#[cfg(target_os = "windows")]
use windows_sys::Win32::UI::Shell::ShellExecuteW;
#[cfg(target_os = "windows")]
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::models::{UpdateCheckResult, UpdateProgress};

pub const GITHUB_REPO_OWNER: &str = "mohen-ink";
pub const GITHUB_REPO_NAME: &str = "MoMount";
pub const GITHUB_REPO_URL: &str = "https://github.com/mohen-ink/MoMount";
pub const GITHUB_RELEASES_URL: &str = "https://github.com/mohen-ink/MoMount/releases";
const GITHUB_LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/mohen-ink/MoMount/releases/latest";

const MIN_INSTALLER_BYTES: u64 = 1_048_576; // 1 MiB sanity threshold
const UPDATE_FILE_PREFIX: &str = "MoMount-Update-";
const STALE_INSTALLER_MIN_AGE: Duration = Duration::from_secs(5 * 60);
#[cfg(any(test, target_os = "windows"))]
const WINDOWS_NSIS_UPDATE_ARGS: &str = "/P /UPDATE /R";

#[derive(Debug, Deserialize)]
struct GitHubRelease {
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    html_url: Option<String>,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Debug, Deserialize)]
struct GitHubAsset {
    name: String,
    #[serde(default)]
    size: u64,
    browser_download_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedVersion {
    major: u64,
    minor: u64,
    patch: u64,
    prerelease: Option<String>,
}

fn parse_version(raw: &str) -> Option<ParsedVersion> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let without_build = trimmed.split('+').next().unwrap_or(trimmed);
    let (core, prerelease) = match without_build.split_once('-') {
        Some((c, pre)) => (c, Some(pre.to_string()).filter(|s| !s.is_empty())),
        None => (without_build, None),
    };

    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;

    Some(ParsedVersion {
        major,
        minor,
        patch,
        prerelease,
    })
}

fn compare_prerelease(a: &str, b: &str) -> Ordering {
    let a_parts: Vec<&str> = a.split('.').collect();
    let b_parts: Vec<&str> = b.split('.').collect();
    let max_len = a_parts.len().max(b_parts.len());

    for idx in 0..max_len {
        match (a_parts.get(idx), b_parts.get(idx)) {
            (Some(x), Some(y)) => {
                let ord = match (x.parse::<u64>(), y.parse::<u64>()) {
                    (Ok(xn), Ok(yn)) => xn.cmp(&yn),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => x.cmp(y),
                };
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(_), None) => return Ordering::Greater,
            (None, Some(_)) => return Ordering::Less,
            (None, None) => break,
        }
    }
    Ordering::Equal
}

/// Returns `true` when `candidate` represents a strictly newer semver than `current`.
pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    let (Some(cur), Some(cand)) = (parse_version(current), parse_version(candidate)) else {
        return false;
    };

    match (cand.major, cand.minor, cand.patch).cmp(&(cur.major, cur.minor, cur.patch)) {
        Ordering::Greater => true,
        Ordering::Less => false,
        Ordering::Equal => match (&cur.prerelease, &cand.prerelease) {
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (None, None) => false,
            (Some(a), Some(b)) => compare_prerelease(b, a) == Ordering::Greater,
        },
    }
}

fn normalize_version_str(raw: &str) -> String {
    raw.trim().trim_start_matches(['v', 'V']).to_string()
}

#[cfg(target_os = "windows")]
use select_windows_installer_asset as select_installer_asset;
#[cfg(target_os = "macos")]
use select_macos_installer_asset as select_installer_asset;

#[cfg(any(test, target_os = "windows"))]
fn select_windows_installer_asset(assets: &[GitHubAsset]) -> Option<&GitHubAsset> {
    // Prefer NSIS x64 setup exe, then any setup exe, then any non-sig .exe
    assets
        .iter()
        .find(|a| {
            let lower = a.name.to_ascii_lowercase();
            lower.ends_with(".exe") && lower.contains("setup") && lower.contains("x64")
        })
        .or_else(|| {
            assets.iter().find(|a| {
                let lower = a.name.to_ascii_lowercase();
                lower.ends_with(".exe") && lower.contains("setup")
            })
        })
        .or_else(|| {
            assets
                .iter()
                .find(|a| a.name.to_ascii_lowercase().ends_with(".exe"))
        })
}

#[cfg(any(test, target_os = "macos"))]
fn select_macos_installer_asset(assets: &[GitHubAsset]) -> Option<&GitHubAsset> {
    assets
        .iter()
        .filter_map(|asset| {
            let name = asset.name.to_ascii_lowercase();
            if !name.ends_with(".dmg") {
                return None;
            }
            let priority = if name.contains("aarch64") || name.contains("arm64") {
                0
            } else if name.contains("universal") {
                1
            } else {
                2
            };
            Some((priority, asset))
        })
        .min_by_key(|&(priority, _)| priority)
        .map(|(_, asset)| asset)
}

#[cfg(any(test, target_os = "macos"))]
fn valid_dmg_download(downloaded: u64, header: &[u8]) -> bool {
    let header = header.trim_ascii_start().to_ascii_lowercase();
    downloaded >= MIN_INSTALLER_BYTES
        && !header.starts_with(b"<html")
        && !header.starts_with(b"<!doctype")
}

fn find_sha256_for_asset(checksums_text: &str, asset_name: &str) -> Option<String> {
    let target_lower = asset_name.to_ascii_lowercase();
    for line in checksums_text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        let Some(file) = parts.next() else {
            continue;
        };
        let clean_file = file.trim_start_matches('*');
        let file_name = Path::new(clean_file)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(clean_file);
        if file_name.to_ascii_lowercase() == target_lower
            && hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

fn build_http_client(current_version: &str, timeout_secs: u64) -> anyhow::Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(format!("MoMount/{current_version} (+{GITHUB_REPO_URL})"))
        .connect_timeout(Duration::from_secs(12))
        .timeout(Duration::from_secs(timeout_secs))
        .build()
        .context("failed to build HTTP client")
}

/// Checks GitHub Releases (`mohen-ink/MoMount`) for a newer version.
pub async fn check_for_updates(current_version: &str) -> anyhow::Result<UpdateCheckResult> {
    let current_norm = normalize_version_str(current_version);
    let client = build_http_client(&current_norm, 20)?;

    let resp = client
        .get(GITHUB_LATEST_RELEASE_API)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .send()
        .await
        .context("无法连接到 GitHub 更新服务器，请检查网络连接")?;

    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        // Repository exists but has no published release yet.
        return Ok(UpdateCheckResult {
            has_update: false,
            current_version: current_norm.clone(),
            latest_version: current_norm,
            release_name: String::new(),
            release_notes: String::new(),
            published_at: None,
            release_url: GITHUB_RELEASES_URL.to_string(),
            asset_name: None,
            asset_size: None,
            download_url: None,
            sha256: None,
        });
    }

    if !resp.status().is_success() {
        anyhow::bail!("GitHub Releases API 返回异常状态码：HTTP {}", resp.status());
    }

    let release: GitHubRelease = resp
        .json()
        .await
        .context("解析 GitHub Release 数据失败")?;

    let latest_version = normalize_version_str(&release.tag_name);
    let has_update = is_newer_version(&current_norm, &latest_version);
    let release_name = release
        .name
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("v{latest_version}"));
    let release_notes = release.body.unwrap_or_default().trim().to_string();
    let release_url = release
        .html_url
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| GITHUB_RELEASES_URL.to_string());

    let installer = select_installer_asset(&release.assets);
    let asset_name = installer.map(|a| a.name.clone());
    let asset_size = installer.map(|a| a.size).filter(|&sz| sz > 0);
    let download_url = installer.map(|a| a.browser_download_url.clone());

    let mut sha256 = None;
    if has_update {
        if let Some(ref target_name) = asset_name {
            if let Some(sums_asset) = release.assets.iter().find(|a| {
                let lower = a.name.to_ascii_lowercase();
                lower == "sha256sums.txt" || lower == "checksums.txt"
            }) {
                if let Ok(sums_resp) = client.get(&sums_asset.browser_download_url).send().await {
                    if sums_resp.status().is_success() {
                        if let Ok(text) = sums_resp.text().await {
                            sha256 = find_sha256_for_asset(&text, target_name);
                        }
                    }
                }
            }
        }
    }

    Ok(UpdateCheckResult {
        has_update,
        current_version: current_norm,
        latest_version,
        release_name,
        release_notes,
        published_at: release.published_at,
        release_url,
        asset_name,
        asset_size,
        download_url,
        sha256,
    })
}

fn is_allowed_download_url(url: &str) -> bool {
    url.starts_with("https://github.com/mohen-ink/MoMount/releases/download/")
        || url.starts_with("https://objects.githubusercontent.com/")
        || url.starts_with("https://release-assets.githubusercontent.com/")
}

/// Downloads and verifies the platform installer, returning its temporary path.
pub async fn download_update_installer<F>(
    update: &UpdateCheckResult,
    on_progress: F,
) -> anyhow::Result<PathBuf>
where
    F: Fn(UpdateProgress) + Send + Sync,
{
    #[cfg(target_os = "windows")]
    let (platform, extension, installing) = ("Windows", "exe", "校验通过，正在启动安装程序并自动重启 MoMount...");
    #[cfg(target_os = "macos")]
    let (platform, extension, installing) = ("macOS", "dmg", "校验通过，正在打开安装包（DMG）...");

    let download_url = update
        .download_url
        .as_deref()
        .filter(|u| !u.trim().is_empty())
        .ok_or_else(|| anyhow::anyhow!("该版本未包含 {platform} 安装包，请前往 GitHub Release 页面手动下载"))?;

    if !is_allowed_download_url(download_url) {
        anyhow::bail!("非预期的更新下载地址：{download_url}");
    }

    let emit = |stage: &str, percent: u8, downloaded_bytes: u64, total_bytes: u64, message: String| {
        on_progress(UpdateProgress {
            stage: stage.to_string(),
            percent,
            downloaded_bytes,
            total_bytes,
            message,
        });
    };

    emit(
        "downloading",
        1,
        0,
        update.asset_size.unwrap_or(0),
        format!("正在连接 GitHub 下载 v{}...", update.latest_version),
    );

    let client = build_http_client(&update.current_version, 600)?;
    let mut resp = client
        .get(download_url)
        .send()
        .await
        .context("下载更新包失败，请检查网络连接")?;

    if !resp.status().is_success() {
        anyhow::bail!("下载更新包返回异常状态码：HTTP {}", resp.status());
    }

    let total_bytes = resp
        .content_length()
        .or(update.asset_size)
        .unwrap_or(0);

    let safe_ver: String = update
        .latest_version
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' })
        .collect();
    let installer_path = std::env::temp_dir().join(format!(
        "{UPDATE_FILE_PREFIX}{safe_ver}-{}.{extension}",
        Uuid::new_v4().simple()
    ));

    let download_res: anyhow::Result<String> = async {
        let mut file = tokio::fs::File::create(&installer_path)
            .await
            .with_context(|| format!("无法创建临时更新文件 {}", installer_path.display()))?;
        let mut hasher = Sha256::new();
        let mut downloaded: u64 = 0;
        let mut last_pct: u8 = 1;
        const HEADER_BYTES: usize = 512;
        let mut header = Vec::with_capacity(HEADER_BYTES);

        while let Some(chunk) = resp
            .chunk()
            .await
            .context("下载更新包过程中连接中断")?
        {
            let take = (HEADER_BYTES - header.len()).min(chunk.len());
            header.extend_from_slice(&chunk[..take]);
            hasher.update(&chunk);
            file.write_all(&chunk)
                .await
                .context("写入更新包失败")?;
            downloaded += chunk.len() as u64;

            let pct = if total_bytes > 0 {
                ((downloaded.saturating_mul(92)) / total_bytes).clamp(1, 92) as u8
            } else {
                last_pct.saturating_add(1).min(88)
            };

            if pct > last_pct {
                last_pct = pct;
                let msg = if total_bytes > 0 {
                    format!(
                        "正在下载更新 ({:.1} MB / {:.1} MB)...",
                        downloaded as f64 / (1024.0 * 1024.0),
                        total_bytes as f64 / (1024.0 * 1024.0)
                    )
                } else {
                    format!(
                        "正在下载更新 ({:.1} MB)...",
                        downloaded as f64 / (1024.0 * 1024.0)
                    )
                };
                emit("downloading", pct, downloaded, total_bytes, msg);
            }
        }

        file.flush().await.context("刷新更新包缓冲失败")?;

        #[cfg(target_os = "macos")]
        if !valid_dmg_download(downloaded, &header) {
            anyhow::bail!("下载的文件不是有效的 macOS 安装包");
        }
        #[cfg(target_os = "windows")]
        if downloaded < MIN_INSTALLER_BYTES || !header.starts_with(b"MZ") {
            anyhow::bail!("下载的文件不是有效的 Windows 安装程序");
        }

        emit(
            "verifying",
            95,
            downloaded,
            total_bytes.max(downloaded),
            "正在校验安装包完整性...".to_string(),
        );

        let digest = hasher.finalize();
        let actual_hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        Ok(actual_hex)
    }
    .await;

    let actual_hex = match download_res {
        Ok(hex) => hex,
        Err(err) => {
            let _ = tokio::fs::remove_file(&installer_path).await;
            return Err(err);
        }
    };

    if let Some(ref expected) = update.sha256 {
        if actual_hex != expected.to_ascii_lowercase() {
            let _ = tokio::fs::remove_file(&installer_path).await;
            anyhow::bail!("安装包 SHA-256 校验不匹配，已取消安装以保障安全");
        }
    }

    emit(
        "installing",
        98,
        total_bytes,
        total_bytes,
        installing.to_string(),
    );

    Ok(installer_path)
}

/// Removes leftover temporary update installers from previous runs.
pub fn cleanup_stale_installers() {
    cleanup_stale_installers_in(&std::env::temp_dir(), STALE_INSTALLER_MIN_AGE);
}

fn cleanup_stale_installers_in(dir: &Path, min_age: Duration) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        let is_installer = name.starts_with(UPDATE_FILE_PREFIX)
            && (lower.ends_with(".exe") || lower.ends_with(".dmg"));
        if !is_installer {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        if min_age > Duration::ZERO {
            let Ok(modified) = meta.modified() else {
                continue;
            };
            let Ok(age) = now.duration_since(modified) else {
                continue;
            };
            if age < min_age {
                continue;
            }
        }
        let _ = std::fs::remove_file(&path);
    }
}

#[cfg(target_os = "windows")]
/// Launches the downloaded Tauri NSIS installer directly via `ShellExecuteW`
/// with `/P /UPDATE /R` (passive progress UI, update mode, automatic relaunch).
pub fn launch_installer(installer_path: &Path) -> anyhow::Result<()> {
    let verb_w: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();
    let file_w: Vec<u16> = installer_path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let params_w: Vec<u16> = WINDOWS_NSIS_UPDATE_ARGS
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    // SAFETY: `verb_w`, `file_w`, and `params_w` are valid NUL-terminated UTF-16 strings
    // that outlive the `ShellExecuteW` call.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb_w.as_ptr(),
            file_w.as_ptr(),
            params_w.as_ptr(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if (result as isize) <= 32 {
        anyhow::bail!(
            "无法启动更新安装程序（ShellExecuteW 返回错误码 {}）",
            result as isize
        );
    }

    Ok(())
}

#[cfg(target_os = "macos")]
pub fn launch_installer(installer_path: &Path) -> anyhow::Result<()> {
    let status = std::process::Command::new("/usr/bin/open")
        .arg(installer_path)
        .status()
        .context("无法打开更新安装包（DMG）")?;
    anyhow::ensure!(status.success(), "打开更新安装包（DMG）失败：{status}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_handles_v_prefix_and_prereleases() {
        assert!(is_newer_version("0.1.0", "0.1.1"));
        assert!(is_newer_version("0.1.0", "v0.2.0"));
        assert!(is_newer_version("v0.1.0", "1.0.0"));
        assert!(is_newer_version("0.2.0-beta.1", "0.2.0"));
        assert!(is_newer_version("0.2.0-beta.1", "0.2.0-beta.2"));
        assert!(is_newer_version("0.2.0-alpha.9", "0.2.0-beta.1"));

        assert!(!is_newer_version("0.1.0", "0.1.0"));
        assert!(!is_newer_version("0.2.0", "v0.1.9"));
        assert!(!is_newer_version("0.2.0", "0.2.0-rc.1"));
        assert!(!is_newer_version("invalid", "0.2.0"));
    }

    #[test]
    fn checksum_parser_matches_exact_asset_name() {
        let sample = "\
e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855  MoMount_0.2.0_x64-setup.exe
0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef *other.zip
";
        assert_eq!(
            find_sha256_for_asset(sample, "MoMount_0.2.0_x64-setup.exe"),
            Some("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855".to_string())
        );
        assert_eq!(find_sha256_for_asset(sample, "missing.exe"), None);
    }

    fn asset(name: &str) -> GitHubAsset {
        GitHubAsset {
            name: name.to_string(),
            size: 0,
            browser_download_url: String::new(),
        }
    }

    #[test]
    fn windows_prefers_x64_setup_then_setup_then_any_exe() {
        let assets = ["arm64.dmg", "app.exe", "setup.exe", "x64-setup.EXE"].map(asset);
        assert!(select_windows_installer_asset(&assets[..1]).is_none());
        assert_eq!(select_windows_installer_asset(&assets[..2]).unwrap().name, "app.exe");
        assert_eq!(select_windows_installer_asset(&assets[..3]).unwrap().name, "setup.exe");
        assert_eq!(select_windows_installer_asset(&assets).unwrap().name, "x64-setup.EXE");
    }

    #[test]
    fn macos_prefers_arm_then_universal_then_any_dmg() {
        for arm in ["app_aarch64.dmg", "app_ARM64.DMG"] {
            let assets = ["x64-setup.exe", "app.dmg.sig", "app_x64.dmg", "universal.dmg", arm].map(asset);
            assert!(select_macos_installer_asset(&assets[..2]).is_none());
            assert_eq!(select_macos_installer_asset(&assets[..3]).unwrap().name, "app_x64.dmg");
            assert_eq!(select_macos_installer_asset(&assets[..4]).unwrap().name, "universal.dmg");
            assert_eq!(select_macos_installer_asset(&assets).unwrap().name, arm);
        }
    }

    #[test]
    fn dmg_rejects_small_downloads_and_html() {
        assert!(!valid_dmg_download(MIN_INSTALLER_BYTES - 1, b"data"));
        assert!(!valid_dmg_download(MIN_INSTALLER_BYTES, b"  <HTML>"));
        assert!(!valid_dmg_download(MIN_INSTALLER_BYTES, b"\n<!DOCTYPE html>"));
        assert!(valid_dmg_download(MIN_INSTALLER_BYTES, b"data"));
    }

    #[test]
    fn windows_nsis_args_use_passive_update_relaunch() {
        let args: Vec<&str> = WINDOWS_NSIS_UPDATE_ARGS.split_whitespace().collect();
        assert_eq!(args, vec!["/P", "/UPDATE", "/R"]);
    }

    #[test]
    fn cleanup_stale_installers_only_removes_expired_update_packages() {
        let dir = std::env::temp_dir().join(format!("momount-cleanup-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("MoMount-Update-0.1.1-abc.exe");
        let dmg = dir.join("MoMount-Update-0.1.1-def.dmg");
        let other = dir.join("keep-me.exe");
        let other_ext = dir.join("MoMount-Update-0.1.1-abc.txt");
        for f in [&exe, &dmg, &other, &other_ext] {
            std::fs::write(f, b"test").unwrap();
        }

        // Fresh files should be kept when min_age is non-zero.
        cleanup_stale_installers_in(&dir, Duration::from_secs(60));
        assert!(exe.exists());
        assert!(dmg.exists());
        assert!(other.exists());
        assert!(other_ext.exists());

        // Expired installers should be deleted while unrelated files remain untouched.
        cleanup_stale_installers_in(&dir, Duration::ZERO);
        assert!(!exe.exists());
        assert!(!dmg.exists());
        assert!(other.exists());
        assert!(other_ext.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
