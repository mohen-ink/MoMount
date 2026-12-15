use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::Mutex;
use std::time::Duration;

use crate::models::{LocalDriveInfo, WinFspInstallProgress};

pub struct JobObjectGuard {
    pids: Mutex<Vec<u32>>,
}

impl JobObjectGuard {
    pub fn new() -> anyhow::Result<Self> {
        Ok(Self {
            pids: Mutex::new(Vec::new()),
        })
    }

    pub fn assign_child(&self, child: &Child) -> anyhow::Result<()> {
        self.pids.lock().unwrap().push(child.id());
        Ok(())
    }

    pub fn untrack_pid(&self, pid: u32) {
        self.pids.lock().unwrap().retain(|&id| id != pid);
    }
}

// Only signal live children. Never target MoMount's inherited process group.
fn signal_child(pid: u32, signal: libc::c_int) -> bool {
    let pid = pid as libc::pid_t;
    unsafe {
        if pid <= 1 || libc::waitpid(pid, std::ptr::null_mut(), libc::WNOHANG) != 0 {
            return false;
        }
        let target = if libc::getpgid(pid) == pid { -pid } else { pid };
        libc::kill(target, signal) == 0
    }
}

impl Drop for JobObjectGuard {
    fn drop(&mut self) {
        let pids = self.pids.get_mut().unwrap();
        pids.retain(|&pid| signal_child(pid, libc::SIGTERM));
        if !pids.is_empty() {
            std::thread::sleep(Duration::from_millis(300));
            for &pid in pids.iter() {
                signal_child(pid, libc::SIGKILL);
            }
        }
    }
}

pub fn detect_winfsp() -> (bool, Option<String>) {
    (true, Some("rclone nfsmount".to_string()))
}

pub async fn download_and_install_winfsp<F>(_on_progress: F) -> anyhow::Result<()>
where
    F: Fn(WinFspInstallProgress) + Send + Sync,
{
    Ok(())
}

pub fn list_local_drives() -> Vec<LocalDriveInfo> {
    Vec::new()
}

pub fn is_drive_letter_in_use(_letter: &str) -> bool {
    false
}

pub fn list_free_drive_letters() -> Vec<String> {
    Vec::new()
}

pub fn normalize_share_path(raw: &str) -> String {
    let path = raw.trim();
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() && !path.is_empty() {
        "/".to_string()
    } else {
        trimmed.to_string()
    }
}

fn run(command: &mut Command) -> anyhow::Result<()> {
    let output = command.output()?;
    anyhow::ensure!(
        output.status.success(),
        "{} failed ({}): {}",
        command.get_program().to_string_lossy(),
        output.status,
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(())
}

pub fn open_in_explorer(target: &str) -> anyhow::Result<()> {
    run(Command::new("/usr/bin/open").arg("--").arg(target))
}

pub fn open_external_url(url: &str) -> anyhow::Result<()> {
    anyhow::ensure!(
        url.starts_with("http://") || url.starts_with("https://"),
        "invalid URL"
    );
    let url = reqwest::Url::parse(url)?;
    anyhow::ensure!(url.has_host(), "invalid URL");
    open_in_explorer(url.as_str())
}

pub fn add_firewall_rules(_rclone_path: &Path) -> anyhow::Result<()> {
    Ok(())
}

pub fn default_device_name() -> String {
    if let Ok(output) = Command::new("/usr/sbin/scutil")
        .args(["--get", "ComputerName"])
        .output()
    {
        let name = String::from_utf8_lossy(&output.stdout);
        if output.status.success() && !name.trim().is_empty() {
            return name.trim().to_string();
        }
    }
    let mut buf = [0u8; 256];
    // SAFETY: the writable buffer is valid for its full length.
    if unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) } == 0 {
        let name = String::from_utf8_lossy(&buf);
        let name = name.trim_end_matches('\0').trim();
        if !name.is_empty() {
            return name.to_string();
        }
    }
    "MoMount-Mac".to_string()
}

pub fn is_mountpoint_active(path: &Path) -> bool {
    let Some(parent) = path.parent() else {
        return false;
    };
    match (path.metadata(), parent.metadata()) {
        (Ok(dir), Ok(parent)) => dir.is_dir() && dir.dev() != parent.dev(),
        _ => false,
    }
}

pub fn force_unmount_path(path: &Path) -> anyhow::Result<()> {
    run(Command::new("/sbin/umount").arg("-f").arg(path))
}

pub fn unmount_path(path: &Path) -> anyhow::Result<()> {
    run(Command::new("/sbin/umount").arg(path))
}

pub fn default_mounts_root() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("MoMount")
}

pub fn normalize_mount_path(path: &Path) -> anyhow::Result<PathBuf> {
    anyhow::ensure!(
        path.is_absolute()
            && path.file_name().is_some()
            && !path
                .components()
                .any(|c| c == std::path::Component::ParentDir),
        "INVALID_MOUNT_PATH"
    );
    let path: PathBuf = path.components().collect();
    anyhow::ensure!(!path.is_symlink(), "INVALID_MOUNT_PATH");
    // Resolve aliases such as /tmp even when the target does not exist yet.
    for ancestor in path.ancestors() {
        match ancestor.canonicalize() {
            Ok(base) if ancestor == path => return Ok(base),
            Ok(base) => return Ok(base.join(path.strip_prefix(ancestor)?)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
        }
    }
    anyhow::bail!("INVALID_MOUNT_PATH")
}

pub fn prepare_mount_dir(path: &Path) -> anyhow::Result<()> {
    let dir = normalize_mount_path(path)?;
    fs::create_dir_all(&dir)?;
    anyhow::ensure!(!dir.is_symlink(), "INVALID_MOUNT_PATH");
    anyhow::ensure!(!is_mountpoint_active(&dir), "MOUNT_PATH_IN_USE");
    anyhow::ensure!(fs::read_dir(dir)?.next().is_none(), "MOUNT_PATH_NOT_EMPTY");
    Ok(())
}

pub fn remove_managed_dir(path: &Path) {
    let root = default_mounts_root();
    if root.is_symlink() || path.is_symlink() || is_mountpoint_active(path) {
        return;
    }
    if let (Ok(root), Ok(dir)) = (root.canonicalize(), path.canonicalize()) {
        if dir != root && dir.starts_with(&root) {
            // rmdir atomically refuses non-empty directories.
            let _ = fs::remove_dir(path);
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct ActiveMount {
    pid: u32,
    mount_path: PathBuf,
}

pub fn active_mounts_file() -> PathBuf {
    crate::config::app_data_dir().join("active_mounts.json")
}

fn read_mounts(file: &Path) -> anyhow::Result<Vec<ActiveMount>> {
    match fs::read(file) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.into()),
    }
}

fn save_mounts(file: &Path, mounts: &[ActiveMount]) -> anyhow::Result<()> {
    if mounts.is_empty() {
        if file.exists() {
            fs::remove_file(file)?;
        }
    } else {
        let tmp = file.with_extension("tmp");
        fs::write(&tmp, serde_json::to_vec(mounts)?)?;
        fs::rename(tmp, file)?;
    }
    Ok(())
}

pub fn update_active_mount(pid: u32, path: &Path, active: bool) -> anyhow::Result<()> {
    // Shutdown stops several mounts in parallel.
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCK.lock().unwrap();
    let file = active_mounts_file();
    let mut mounts = read_mounts(&file)?;
    mounts.retain(|m| m.mount_path != path || (!active && m.pid != pid));
    if active {
        mounts.push(ActiveMount {
            pid,
            mount_path: path.to_owned(),
        });
    }
    save_mounts(&file, &mounts)
}

fn is_orphan_mount(pid: u32, path: &Path) -> bool {
    // A PID may have been reused since the crash. Match the orphan's command too.
    if pid <= 1 || pid > i32::MAX as u32 {
        return false;
    }
    let Ok(out) = Command::new("/bin/ps")
        .args(["-ww", "-p", &pid.to_string(), "-o", "ppid=,command="])
        .output()
    else {
        return false;
    };
    let line = String::from_utf8_lossy(&out.stdout);
    line.split_whitespace().next() == Some("1")
        && line.contains(&format!(
            " nfsmount :sftp: {} --vfs-cache-mode ",
            path.display()
        ))
}

/// Read cached entries without stat() blocking on an unresponsive NFS server.
pub fn nfs_mounted(path: &Path) -> anyhow::Result<bool> {
    use std::os::unix::ffi::OsStrExt;
    let count = unsafe { libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT) };
    anyhow::ensure!(count > 0, "cannot read mount table");
    let mut entries = Vec::<libc::statfs>::with_capacity(count as usize + 8);
    let bytes = entries.capacity() * std::mem::size_of::<libc::statfs>();
    // getfsstat initializes at most the supplied buffer size and returns the entry count.
    let len = unsafe { libc::getfsstat(entries.as_mut_ptr(), bytes as i32, libc::MNT_NOWAIT) };
    anyhow::ensure!(
        len > 0 && (len as usize) < entries.capacity(),
        "incomplete mount table"
    );
    unsafe {
        entries.set_len(len as usize);
    }
    Ok(entries.iter().any(|entry| {
        let kind = unsafe { std::ffi::CStr::from_ptr(entry.f_fstypename.as_ptr()) };
        let name = unsafe { std::ffi::CStr::from_ptr(entry.f_mntonname.as_ptr()) };
        let source = unsafe { std::ffi::CStr::from_ptr(entry.f_mntfromname.as_ptr()) };
        // Never force-unmount a remote NFS export that replaced a stale local mount.
        kind.to_bytes() == b"nfs"
            && name.to_bytes() == path.as_os_str().as_bytes()
            && [b"127.0.0.1:".as_slice(), b"localhost:", b"[::1]:"]
                .iter()
                .any(|prefix| source.to_bytes().starts_with(prefix))
    }))
}

pub fn cleanup_stale_mounts(state_file: &Path) -> anyhow::Result<()> {
    let mut mounts = read_mounts(state_file)?;
    mounts.retain(|m| {
        let path = &m.mount_path;
        if !path.is_absolute() || path.file_name().is_none() {
            return false;
        }
        let orphan = is_orphan_mount(m.pid, path);
        if orphan {
            unsafe {
                libc::kill(m.pid as i32, libc::SIGTERM);
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        if matches!(nfs_mounted(path), Ok(true)) {
            let _ = force_unmount_path(path);
        }
        if orphan && is_orphan_mount(m.pid, path) {
            unsafe {
                libc::kill(m.pid as i32, libc::SIGKILL);
            }
        }
        if nfs_mounted(path).unwrap_or(true) {
            return true;
        }
        remove_managed_dir(path);
        false
    });
    save_mounts(state_file, &mounts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mount_dir_rejects_links_and_nonempty_directories() {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let dir = root.join("target");
        let link = root.join("alias");
        assert!(prepare_mount_dir(Path::new("relative")).is_err());
        prepare_mount_dir(&dir).unwrap();
        std::os::unix::fs::symlink(&dir, &link).unwrap();
        assert!(prepare_mount_dir(&link).is_err());
        fs::write(dir.join("keep"), b"content").unwrap();
        assert!(prepare_mount_dir(&dir).is_err());
        fs::remove_file(dir.join("keep")).unwrap();
        fs::remove_file(link).unwrap();
        fs::remove_dir(dir).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn stale_state_cleanup_preserves_custom_empty_directory() {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let dir = root.join("custom");
        let state = root.join("active_mounts.json");
        fs::create_dir_all(&dir).unwrap();
        save_mounts(
            &state,
            &[ActiveMount {
                pid: 0,
                mount_path: dir.clone(),
            }],
        )
        .unwrap();
        assert_eq!(read_mounts(&state).unwrap().len(), 1);
        assert!(!state.with_extension("tmp").exists());
        cleanup_stale_mounts(&state).unwrap();
        assert!(!state.exists());
        assert!(dir.is_dir());
        fs::remove_dir(dir).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn normalize_posix_paths() {
        assert_eq!(normalize_share_path("  /Users/共享/// "), "/Users/共享");
        assert_eq!(normalize_share_path("///"), "/");
        assert_eq!(normalize_share_path(" "), "");
    }

    #[test]
    fn empty_directory_is_not_a_mount() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir(&dir).unwrap();
        assert!(!is_mountpoint_active(&dir));
        std::fs::remove_dir(&dir).unwrap();
        assert!(!is_mountpoint_active(&dir));
    }
}
