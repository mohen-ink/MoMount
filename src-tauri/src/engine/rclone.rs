use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::net::TcpListener;
#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Context;
use serde_json::Value;
use tokio::net::TcpStream;
use tokio::sync::Mutex as AsyncMutex;
use uuid::Uuid;
#[cfg(target_os = "windows")]
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

#[cfg(target_os = "macos")]
use crate::platform;
use crate::config::vfs_cache_root;
use crate::crypto::rclone_obscure;
use crate::engine::{
    BoxFuture, MountEngine, MountHandle, MountStartParams, MountStats, ShareEngine, ShareHandle,
    ShareStartParams,
};
use crate::platform::{normalize_share_path, JobObjectGuard};

#[cfg(target_os = "windows")]
const RCLONE_BIN_PLAIN: &str = "rclone.exe";
#[cfg(target_os = "windows")]
const RCLONE_BIN_TRIPLE: &str = "rclone-x86_64-pc-windows-msvc.exe";

#[cfg(target_os = "macos")]
const RCLONE_BIN_PLAIN: &str = "rclone";
#[cfg(target_os = "macos")]
const RCLONE_BIN_TRIPLE: &str = "rclone-aarch64-apple-darwin";

fn rclone_command(path: &Path) -> Command {
    let mut cmd = Command::new(path);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
    #[cfg(target_os = "macos")]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    cmd
}

/// Rclone sidecar engine managing share and mount child processes.
pub struct RcloneEngine {
    rclone_path: PathBuf,
    host_key_path: PathBuf,
    job_guard: Arc<JobObjectGuard>,
    rc_client: reqwest::Client,
    host_key_lock: AsyncMutex<()>,
}

impl RcloneEngine {
    /// Creates a new `RcloneEngine` with a child process guard.
    pub fn new(rclone_path: PathBuf, host_key_path: PathBuf) -> anyhow::Result<Self> {
        let job_guard = Arc::new(JobObjectGuard::new()?);
        let rc_client = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_millis(500))
            .build()
            .context("failed to build loopback RC client")?;

        Ok(Self {
            rclone_path,
            host_key_path,
            job_guard,
            rc_client,
            host_key_lock: AsyncMutex::new(()),
        })
    }

    /// Returns the configured path to the `rclone` binary.
    pub fn rclone_path(&self) -> &Path {
        &self.rclone_path
    }

    /// Locates the `rclone` sidecar binary next to the executable, in dev `binaries/`, or on `PATH`.
    pub fn resolve_rclone_path() -> Option<PathBuf> {
        let mut candidates: Vec<PathBuf> = Vec::new();

        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                candidates.push(dir.join(RCLONE_BIN_PLAIN));
                candidates.push(dir.join(RCLONE_BIN_TRIPLE));
                candidates.push(dir.join("binaries").join(RCLONE_BIN_PLAIN));
                candidates.push(dir.join("binaries").join(RCLONE_BIN_TRIPLE));
            }
        }

        candidates.push(PathBuf::from("src-tauri").join("binaries").join(RCLONE_BIN_TRIPLE));
        candidates.push(PathBuf::from("binaries").join(RCLONE_BIN_TRIPLE));
        if let Some(manifest_dir) = option_env!("CARGO_MANIFEST_DIR") {
            candidates.push(
                Path::new(manifest_dir)
                    .join("binaries")
                    .join(RCLONE_BIN_TRIPLE),
            );
        }

        if let Some(found) = candidates.into_iter().find(|p| p.is_file()) {
            return Some(found);
        }

        if let Some(path_var) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&path_var) {
                let candidate = dir.join(RCLONE_BIN_PLAIN);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }

        None
    }

    /// Probes the version string reported by `rclone version`.
    pub async fn probe_version(&self) -> Option<String> {
        let output = tokio::process::Command::from(rclone_command(&self.rclone_path))
            .arg("version")
            .output()
            .await
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        let first_line = stdout.lines().next()?.trim();
        if first_line.is_empty() {
            return None;
        }
        let version = first_line
            .strip_prefix("rclone ")
            .unwrap_or(first_line)
            .trim();
        Some(version.to_string())
    }

    /// Starts an SFTP share server for `params` and waits up to 5s for the TCP listener to accept connections.
    pub async fn start_share(&self, params: ShareStartParams) -> anyhow::Result<ShareHandle> {
        self.start_share_inner(params).await
    }

    /// Stops a running SFTP share server cleanly.
    pub async fn stop_share(&self, handle: &ShareHandle) -> anyhow::Result<()> {
        self.stop_share_inner(handle).await
    }

    /// Starts a mount and waits for RC and the local target.
    pub async fn start_mount(&self, params: MountStartParams) -> anyhow::Result<MountHandle> {
        self.start_mount_inner(params).await
    }

    /// Stops the mount using the platform shutdown sequence.
    pub async fn stop_mount(&self, handle: &MountHandle) -> anyhow::Result<()> {
        self.stop_mount_inner(handle).await
    }

    /// Queries transfer speed from `rclone mount` RC `/core/stats`.
    pub async fn query_stats(&self, handle: &MountHandle) -> anyhow::Result<MountStats> {
        self.query_stats_inner(handle).await
    }

    async fn ensure_host_key(&self) -> anyhow::Result<()> {
        let _guard = self.host_key_lock.lock().await;
        if let Ok(meta) = std::fs::metadata(&self.host_key_path) {
            if meta.is_file() && meta.len() > 0 {
                return Ok(());
            }
        }

        if let Some(parent) = self.host_key_path.parent() {
            std::fs::create_dir_all(parent).with_context(|| {
                format!("failed to create host key dir {}", parent.display())
            })?;
        }

        // Rclone `serve sftp` requires `--key` to already exist when explicitly specified, but
        // auto-generates `id_ed25519` into `<cache-dir>/serve-sftp/` when `--key` is omitted.
        let temp_root = std::env::temp_dir().join(format!("momount-keygen-{}", Uuid::new_v4()));
        let serve_root = temp_root.join("empty");
        let cache_dir = temp_root.join("cache");
        std::fs::create_dir_all(&serve_root)?;
        std::fs::create_dir_all(&cache_dir)?;

        let port = pick_free_loopback_port()?;
        let mut cmd = rclone_command(&self.rclone_path);
        cmd.args([
            "serve",
            "sftp",
            &normalize_share_path(&serve_root.to_string_lossy()),
            "--addr",
            &format!("127.0.0.1:{port}"),
            "--user",
            "keygen",
            "--cache-dir",
            &cache_dir.to_string_lossy(),
            "--no-auth=false",
        ])
        .env("RCLONE_PASS", Uuid::new_v4().simple().to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

        let mut child = cmd
            .spawn()
            .context("failed to spawn rclone to generate SFTP host key")?;
        let _ = self.job_guard.assign_child(&child);

        let generated_key = cache_dir.join("serve-sftp").join("id_ed25519");
        let deadline = Instant::now() + Duration::from_secs(4);
        let mut ready = false;
        while Instant::now() < deadline {
            if generated_key.is_file()
                && std::fs::metadata(&generated_key)
                    .map(|m| m.len() > 0)
                    .unwrap_or(false)
            {
                ready = true;
                break;
            }
            if matches!(child.try_wait(), Ok(Some(_))) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }

        let _ = child.kill();
        let _ = child.wait();
        #[cfg(target_os = "macos")]
        self.job_guard.untrack_pid(child.id());

        let copy_res = if ready {
            let tmp_dest = PathBuf::from(format!("{}.tmp", self.host_key_path.display()));
            std::fs::copy(&generated_key, &tmp_dest)
                .and_then(|_| std::fs::rename(&tmp_dest, &self.host_key_path))
                .with_context(|| {
                    format!(
                        "failed to save generated SFTP host key to {}",
                        self.host_key_path.display()
                    )
                })
        } else {
            Err(anyhow::anyhow!(
                "timed out generating SFTP host key via rclone"
            ))
        };

        let _ = std::fs::remove_dir_all(&temp_root);
        copy_res
    }

    async fn start_share_inner(&self, params: ShareStartParams) -> anyhow::Result<ShareHandle> {
        self.ensure_host_key().await?;

        let normalized_path = normalize_share_path(&params.local_path);
        anyhow::ensure!(
            !normalized_path.is_empty(),
            "local share path cannot be empty"
        );

        let addr = format!("0.0.0.0:{}", params.port);
        let key_arg = self.host_key_path.to_string_lossy().to_string();

        let mut cmd = rclone_command(&self.rclone_path);
        cmd.args([
            "serve",
            "sftp",
            &normalized_path,
            "--addr",
            &addr,
            "--user",
            "momount",
            "--key",
            &key_arg,
            "--no-auth=false",
        ]);
        if params.read_only {
            cmd.arg("--read-only");
        }
        cmd.env("RCLONE_PASS", &params.password)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());

        let mut child = cmd
            .spawn()
            .with_context(|| format!("failed to spawn rclone serve sftp for {}", params.share_id))?;
        if let Err(err) = self.job_guard.assign_child(&child) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(err);
        }

        let pid = child.id();
        let stderr_lines = drain_stderr_tail(&mut child);
        let child_slot = Arc::new(Mutex::new(Some(child)));

        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(status) = try_wait_slot(&child_slot) {
                #[cfg(target_os = "macos")]
                self.job_guard.untrack_pid(pid);
                let tail = read_stderr_tail(&stderr_lines);
                anyhow::bail!(
                    "rclone serve sftp exited early ({status}): {tail}"
                );
            }

            if let Ok(Ok(_stream)) = tokio::time::timeout(
                Duration::from_millis(250),
                TcpStream::connect(("127.0.0.1", params.port)),
            )
            .await
            {
                break;
            }

            if Instant::now() >= deadline {
                terminate_child_slot(child_slot).await;
                #[cfg(target_os = "macos")]
                self.job_guard.untrack_pid(pid);
                let tail = read_stderr_tail(&stderr_lines);
                anyhow::bail!(
                    "timed out waiting for SFTP listener on port {}: {tail}",
                    params.port
                );
            }

            tokio::time::sleep(Duration::from_millis(100)).await;
        }

        Ok(ShareHandle {
            share_id: params.share_id,
            port: params.port,
            pid,
            child: child_slot,
        })
    }

    async fn stop_share_inner(&self, handle: &ShareHandle) -> anyhow::Result<()> {
        terminate_child_slot(Arc::clone(&handle.child)).await;
        #[cfg(target_os = "macos")]
        self.job_guard.untrack_pid(handle.pid);
        Ok(())
    }

    async fn start_mount_inner(&self, params: MountStartParams) -> anyhow::Result<MountHandle> {
        let rc_port = pick_free_loopback_port()?;
        let rc_token = Uuid::new_v4().simple().to_string();
        let obscured_pass = rclone_obscure(&params.password)?;

        let cache_dir = vfs_cache_root().join(&params.mount_id);
        std::fs::create_dir_all(&cache_dir)
            .with_context(|| format!("failed to create VFS cache dir {}", cache_dir.display()))?;
        let cache_dir_str = cache_dir.to_string_lossy().to_string();
        let rc_addr = format!("127.0.0.1:{rc_port}");
        let mut cmd = rclone_command(&self.rclone_path);
        #[cfg(target_os = "windows")]
        let (drive_letter, drive_root) = {
            let ch = crate::platform::parse_drive_letter(&params.drive_letter)
                .with_context(|| format!("invalid drive letter: {}", params.drive_letter))?;
            // Recheck after authentication and teardown of a previous handle.
            anyhow::ensure!(
                !crate::platform::is_drive_letter_in_use(&ch.to_string()),
                "DRIVE_IN_USE"
            );
            cmd.args([
                "mount",
                ":sftp:",
                &format!("{ch}:"),
                "--volname",
                &sanitize_volname(&params.volname),
            ]);
            (ch.to_string(), format!("{ch}:\\"))
        };
        #[cfg(target_os = "macos")]
        let (drive_letter, drive_root) = {
            let path = Path::new(params.mount_path.as_deref().context("INVALID_MOUNT_PATH")?);
            platform::prepare_mount_dir(path)?;
            cmd.args(["nfsmount", ":sftp:"]).arg(path);
            (String::new(), path.to_owned())
        };
        cmd.args([
            "--vfs-cache-mode",
            "full",
            "--vfs-cache-max-age",
            "10m",
            "--vfs-cache-max-size",
            "2G",
            "--vfs-write-back",
            "1s",
            "--buffer-size",
            "0",
            "--vfs-read-chunk-size",
            "1M",
            "--vfs-read-chunk-size-limit",
            "32M",
            "--vfs-fast-fingerprint",
            "--dir-cache-time",
            "15s",
            "--attr-timeout",
            "1s",
            "--poll-interval",
            "0",
            "--contimeout",
            "2s",
            "--timeout",
            "15s",
            "--low-level-retries",
            "1",
            "--retries",
            "1",
            "--cache-dir",
            &cache_dir_str,
            "--rc",
            "--rc-addr",
            &rc_addr,
            "--rc-user",
            "rc",
            "--rc-pass",
            &rc_token,
        ]);
        #[cfg(target_os = "macos")]
        cmd.args(["--noappledouble", "--noapplexattr"]);
        if params.read_only {
            cmd.arg("--read-only");
        }

        cmd.env("RCLONE_SFTP_HOST", &params.ip)
            .env("RCLONE_SFTP_PORT", params.sftp_port.to_string())
            .env("RCLONE_SFTP_USER", "momount")
            .env("RCLONE_SFTP_PASS", &obscured_pass)
            .env("RCLONE_SFTP_DISABLE_HASHCHECK", "true")
            .env("RCLONE_SFTP_IDLE_TIMEOUT", "15s")
            .env("RCLONE_SFTP_CONCURRENCY", "64")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());

        let mut child = cmd
            .spawn()
            .inspect_err(|_| {
                #[cfg(target_os = "macos")]
                if let Some(path) = &params.mount_path {
                    platform::remove_managed_dir(Path::new(path));
                }
            })
            .with_context(|| format!("failed to spawn rclone mount for {}", params.mount_id))?;
        if let Err(err) = self.job_guard.assign_child(&child) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(err);
        }

        let pid = child.id();
        let stderr_lines = drain_stderr_tail(&mut child);
        let child_slot = Arc::new(Mutex::new(Some(child)));

        let handle = MountHandle {
            mount_id: params.mount_id,
            drive_letter,
            mount_path: params.mount_path,
            pid,
            rc_port,
            rc_token,
            child: child_slot,
        };
        let pid_url = format!("http://127.0.0.1:{rc_port}/core/pid");
        let timeout = Duration::from_secs(if cfg!(target_os = "macos") { 8 } else { 6 });
        let ready = tokio::time::timeout(timeout, async {
            loop {
                if let Some(status) = try_wait_slot(&handle.child) {
                    anyhow::bail!(
                        "rclone mount exited early ({status}): {}",
                        read_stderr_tail(&stderr_lines)
                    );
                }
                let rc_ready = self
                    .rc_client
                    .post(&pid_url)
                    .basic_auth("rc", Some(&handle.rc_token))
                    .timeout(Duration::from_millis(500))
                    .send()
                    .await
                    .is_ok_and(|r| r.status() == 200);
                if rc_ready {
                    let root = drive_root.clone();
                    let mounted = tokio::task::spawn_blocking(move || {
                        #[cfg(target_os = "windows")]
                        return Path::new(&root).exists();
                        #[cfg(target_os = "macos")]
                        return platform::is_mountpoint_active(&root);
                    })
                    .await?;
                    if mounted {
                        #[cfg(target_os = "macos")]
                        platform::update_active_mount(pid, &drive_root, true)?;
                        return Ok(());
                    }
                }
                tokio::time::sleep(Duration::from_millis(120)).await;
            }
        })
        .await
        .unwrap_or_else(|_| {
            Err(anyhow::anyhow!(
                "timed out waiting for mount: {}",
                read_stderr_tail(&stderr_lines)
            ))
        });
        if let Err(err) = ready {
            let _ = self.stop_mount_inner(&handle).await;
            return Err(err);
        }
        Ok(handle)
    }

    #[cfg(target_os = "macos")]
    async fn wait_for_uploads(&self, handle: &MountHandle) -> anyhow::Result<()> {
        let url = format!("http://127.0.0.1:{}/vfs/stats", handle.rc_port);
        loop {
            let stats: Value = self
                .rc_client
                .post(&url)
                .basic_auth("rc", Some(&handle.rc_token))
                .timeout(Duration::from_millis(500))
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?;
            let cache = &stats["diskCache"];
            if cache["uploadsInProgress"] == 0 && cache["uploadsQueued"] == 0 {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
    }

    #[cfg(target_os = "macos")]
    async fn stop_mount_inner(&self, handle: &MountHandle) -> anyhow::Result<()> {
        let path = PathBuf::from(handle.mount_path.as_ref().context("INVALID_MOUNT_PATH")?);
        if handle.is_alive() {
            let _ =
                tokio::time::timeout(Duration::from_secs(5), self.wait_for_uploads(handle)).await;
            if handle.is_alive() {
                unsafe {
                    libc::kill(handle.pid as i32, libc::SIGTERM);
                }
            }
            let deadline = Instant::now() + Duration::from_secs(3);
            while handle.is_alive() && Instant::now() < deadline {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
        let timed_out = handle.is_alive();
        let dir = path.clone();
        let unmount = tokio::task::spawn_blocking(move || {
            if timed_out
                || platform::nfs_mounted(&dir).unwrap_or(false)
                || platform::is_mountpoint_active(&dir)
            {
                return platform::force_unmount_path(&dir);
            }
            Ok(())
        })
        .await;
        terminate_child_slot(Arc::clone(&handle.child)).await;
        let active =
            platform::nfs_mounted(&path).unwrap_or(false) || platform::is_mountpoint_active(&path);
        if !active {
            platform::remove_managed_dir(&path);
        }
        self.job_guard.untrack_pid(handle.pid);
        if active {
            unmount??;
            anyhow::bail!("MOUNT_PATH_IN_USE");
        }
        platform::update_active_mount(handle.pid, &path, false)
    }

    #[cfg(target_os = "windows")]
    async fn stop_mount_inner(&self, handle: &MountHandle) -> anyhow::Result<()> {
        let quit_url = format!("http://127.0.0.1:{}/core/quit", handle.rc_port);
        let _ = self
            .rc_client
            .post(&quit_url)
            .basic_auth("rc", Some(&handle.rc_token))
            .timeout(Duration::from_millis(500))
            .send()
            .await;

        let wait_deadline = Instant::now() + Duration::from_millis(600);
        while Instant::now() < wait_deadline {
            if !handle.is_alive() {
                // Reap zombie handle cleanly without killing.
                reap_if_exited(&handle.child);
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }

        terminate_child_slot(Arc::clone(&handle.child)).await;
        Ok(())
    }

    async fn query_stats_inner(&self, handle: &MountHandle) -> anyhow::Result<MountStats> {
        let stats_url = format!("http://127.0.0.1:{}/core/stats", handle.rc_port);
        let resp = self
            .rc_client
            .post(&stats_url)
            .basic_auth("rc", Some(&handle.rc_token))
            .timeout(Duration::from_millis(600))
            .send()
            .await
            .context("failed to reach rclone RC /core/stats")?;

        if !resp.status().is_success() {
            anyhow::bail!("rclone RC /core/stats returned HTTP {}", resp.status());
        }

        let json: Value = resp
            .json()
            .await
            .context("invalid JSON from rclone RC /core/stats")?;
        let speed = json
            .get("speed")
            .and_then(|v| {
                v.as_u64()
                    .or_else(|| v.as_f64().map(|f| f.max(0.0).round() as u64))
            })
            .unwrap_or(0);

        Ok(MountStats {
            bytes_per_sec: speed,
        })
    }
}

impl ShareEngine for RcloneEngine {
    fn start_share(&self, params: ShareStartParams) -> BoxFuture<'_, anyhow::Result<ShareHandle>> {
        Box::pin(self.start_share_inner(params))
    }

    fn stop_share<'a>(&'a self, handle: &'a ShareHandle) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(self.stop_share_inner(handle))
    }
}

impl MountEngine for RcloneEngine {
    fn start_mount(&self, params: MountStartParams) -> BoxFuture<'_, anyhow::Result<MountHandle>> {
        Box::pin(self.start_mount_inner(params))
    }

    fn stop_mount<'a>(&'a self, handle: &'a MountHandle) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(self.stop_mount_inner(handle))
    }

    fn query_stats<'a>(&'a self, handle: &'a MountHandle) -> BoxFuture<'a, anyhow::Result<MountStats>> {
        Box::pin(self.query_stats_inner(handle))
    }
}

fn pick_free_loopback_port() -> anyhow::Result<u16> {
    let listener =
        TcpListener::bind("127.0.0.1:0").context("failed to bind ephemeral loopback port")?;
    let port = listener
        .local_addr()
        .context("failed to inspect ephemeral port")?
        .port();
    Ok(port)
}

pub(crate) fn sanitize_volname(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .map(|c| match c {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => ' ',
            other => other,
        })
        .take(32)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "MoMount".to_string()
    } else {
        trimmed.to_string()
    }
}

fn drain_stderr_tail(child: &mut Child) -> Arc<Mutex<VecDeque<String>>> {
    let lines = Arc::new(Mutex::new(VecDeque::with_capacity(32)));
    if let Some(stderr) = child.stderr.take() {
        let sink = Arc::clone(&lines);
        std::thread::spawn(move || {
            let reader = BufReader::new(stderr);
            for line in reader.lines().map_while(Result::ok) {
                if let Ok(mut buf) = sink.lock() {
                    if buf.len() >= 32 {
                        buf.pop_front();
                    }
                    buf.push_back(line);
                }
            }
        });
    }
    lines
}

fn read_stderr_tail(lines: &Arc<Mutex<VecDeque<String>>>) -> String {
    let Ok(buf) = lines.lock() else {
        return String::new();
    };
    buf.iter().cloned().collect::<Vec<_>>().join(" | ")
}

fn try_wait_slot(slot: &Arc<Mutex<Option<Child>>>) -> Option<std::process::ExitStatus> {
    let mut guard = slot.lock().ok()?;
    let child = guard.as_mut()?;
    match child.try_wait() {
        Ok(Some(status)) => {
            *guard = None;
            Some(status)
        }
        _ => None,
    }
}

#[cfg(target_os = "windows")]
fn reap_if_exited(slot: &Arc<Mutex<Option<Child>>>) {
    if let Ok(mut guard) = slot.lock() {
        if let Some(ref mut child) = *guard {
            if matches!(child.try_wait(), Ok(Some(_))) {
                *guard = None;
            }
        }
    }
}

async fn terminate_child_slot(slot: Arc<Mutex<Option<Child>>>) {
    let taken = slot.lock().ok().and_then(|mut g| g.take());
    if let Some(mut child) = taken {
        let _ = tokio::task::spawn_blocking(move || {
            if matches!(child.try_wait(), Ok(None)) {
                let _ = child.kill();
            }
            let _ = child.wait();
        })
        .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_rclone_path_finds_bundled_sidecar() {
        let resolved = RcloneEngine::resolve_rclone_path();
        assert!(
            resolved.as_ref().is_some_and(|p| p.is_file()),
            "expected bundled rclone binary to resolve, got {resolved:?}"
        );
    }

    #[test]
    pub(crate) fn sanitize_volname_handles_forbidden_chars_and_length() {
        assert_eq!(sanitize_volname(""), "MoMount");
        assert_eq!(sanitize_volname("D:\\Media/Films:*?"), "D__Media_Films___");
        let long = "a".repeat(50);
        assert_eq!(sanitize_volname(&long).chars().count(), 32);
    }

    #[tokio::test]
    async fn probe_version_reads_bundled_rclone_version() {
        let rclone_path =
            RcloneEngine::resolve_rclone_path().expect("rclone binary present for test");
        let engine = RcloneEngine::new(
            rclone_path,
            std::env::temp_dir().join("momount_test_unused_host_key"),
        )
        .expect("create RcloneEngine");
        let version = engine.probe_version().await;
        assert!(
            version.as_ref().is_some_and(|v| v.starts_with('v')),
            "expected version starting with 'v', got {version:?}"
        );
    }
}
