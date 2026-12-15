pub mod rclone;

use std::future::Future;
use std::pin::Pin;
use std::process::Child;
use std::sync::{Arc, Mutex};

/// Boxed `Send` future alias used by engine traits for object-safe async dispatch.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Parameters required to start a local SFTP share server.
#[derive(Debug, Clone)]
pub struct ShareStartParams {
    pub share_id: String,
    pub local_path: String,
    pub port: u16,
    pub password: String,
    pub read_only: bool,
}

/// Parameters required to mount a remote SFTP share onto a local drive or directory.
#[derive(Debug, Clone)]
pub struct MountStartParams {
    pub mount_id: String,
    pub ip: String,
    pub sftp_port: u16,
    pub password: String,
    pub drive_letter: String,
    pub mount_path: Option<String>,
    pub volname: String,
    pub read_only: bool,
}

/// Live transfer statistics queried from a mounted drive process.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MountStats {
    pub bytes_per_sec: u64,
}

/// Handle to a running share server process.
#[derive(Debug)]
pub struct ShareHandle {
    pub share_id: String,
    pub port: u16,
    pub pid: u32,
    pub(crate) child: Arc<Mutex<Option<Child>>>,
}

impl ShareHandle {
    /// Returns `true` if the underlying share server process is still running.
    pub fn is_alive(&self) -> bool {
        let Ok(mut guard) = self.child.lock() else {
            return false;
        };
        let Some(ref mut child) = *guard else {
            return false;
        };
        matches!(child.try_wait(), Ok(None))
    }
}

/// Handle to a running mount process and its local RC control endpoint.
#[derive(Debug)]
pub struct MountHandle {
    pub mount_id: String,
    pub drive_letter: String,
    pub mount_path: Option<String>,
    pub pid: u32,
    pub rc_port: u16,
    pub rc_token: String,
    pub(crate) child: Arc<Mutex<Option<Child>>>,
}

impl MountHandle {
    /// Returns `true` if the underlying mount process is still running.
    pub fn is_alive(&self) -> bool {
        let Ok(mut guard) = self.child.lock() else {
            return false;
        };
        let Some(ref mut child) = *guard else {
            return false;
        };
        matches!(child.try_wait(), Ok(None))
    }
}

/// Engine abstraction for serving local directories over SFTP.
pub trait ShareEngine: Send + Sync {
    fn start_share(&self, params: ShareStartParams) -> BoxFuture<'_, anyhow::Result<ShareHandle>>;
    fn stop_share<'a>(&'a self, handle: &'a ShareHandle) -> BoxFuture<'a, anyhow::Result<()>>;
    fn is_share_alive(&self, handle: &ShareHandle) -> bool {
        handle.is_alive()
    }
}

/// Engine abstraction for mounting remote SFTP shares as local virtual drives.
pub trait MountEngine: Send + Sync {
    fn start_mount(&self, params: MountStartParams) -> BoxFuture<'_, anyhow::Result<MountHandle>>;
    fn stop_mount<'a>(&'a self, handle: &'a MountHandle) -> BoxFuture<'a, anyhow::Result<()>>;
    fn query_stats<'a>(&'a self, handle: &'a MountHandle) -> BoxFuture<'a, anyhow::Result<MountStats>>;
    fn is_mount_alive(&self, handle: &MountHandle) -> bool {
        handle.is_alive()
    }
}
