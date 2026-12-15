use std::collections::BTreeSet;
use std::path::Path;

use get_if_addrs::{get_if_addrs, IfAddr};

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub use windows::*;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;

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

/// Returns actual allocated disk bytes for a regular file, accounting for sparse VFS cache files.
fn allocated_file_bytes(_path: &Path, meta: &std::fs::Metadata) -> u64 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        meta.blocks().saturating_mul(512)
    }
    #[cfg(target_os = "windows")]
    {
        windows::allocated_file_bytes(_path, meta)
    }
}

/// Computes actual allocated size in bytes of all regular files under `path` without following symlinks.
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
            let entry_path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&entry_path) else {
                continue;
            };
            let file_type = meta.file_type();
            if file_type.is_symlink() {
                continue;
            }
            if file_type.is_file() {
                total = total.saturating_add(allocated_file_bytes(&entry_path, &meta));
            } else if file_type.is_dir() {
                stack.push(entry_path);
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
            let len = allocated_file_bytes(&entry_path, &meta);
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

/// Returns `true` for real LAN IPv4 addresses, excluding loopback, link-local,
/// unspecified, and RFC 2544 / proxy fake-IP TUN ranges (`198.18.0.0/15`).
pub fn is_usable_lan_ipv4(ip: std::net::Ipv4Addr) -> bool {
    let octets = ip.octets();
    let is_fake_ip_tun = octets[0] == 198 && (octets[1] == 18 || octets[1] == 19);
    !ip.is_loopback() && !ip.is_link_local() && !ip.is_unspecified() && !is_fake_ip_tun
}

/// Returns unique non-loopback, non-link-local local IPv4 addresses.
pub fn get_local_ipv4s() -> Vec<String> {
    let Ok(ifaces) = get_if_addrs() else {
        return Vec::new();
    };

    let mut ips = BTreeSet::new();
    for iface in ifaces {
        if let IfAddr::V4(v4) = iface.addr {
            if is_usable_lan_ipv4(v4.ip) {
                ips.insert(v4.ip.to_string());
            }
        }
    }
    ips.into_iter().collect()
}

#[cfg(unix)]
#[test]
fn sparse_cache_counts_only_allocated_bytes() -> std::io::Result<()> {
    use std::fs;
    use std::io::Write;

    let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    fs::create_dir(&dir)?;
    let mut file = fs::File::create(dir.join("sparse"))?;
    file.set_len(10 * 1024 * 1024)?;
    file.write_all(&[1; 4096])?;
    // APFS can allocate the entire extent on the first write.
    #[cfg(target_os = "macos")]
    {
        use std::os::fd::AsRawFd;
        let hole = libc::fpunchhole_t {
            fp_flags: 0,
            reserved: 0,
            fp_offset: 4096,
            fp_length: 10 * 1024 * 1024 - 4096,
        };
        // SAFETY: The file is open for writing and hole describes an aligned range.
        if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_PUNCHHOLE, &hole) } == -1 {
            return Err(std::io::Error::last_os_error());
        }
    }
    file.sync_all()?;
    drop(file);

    let bytes = compute_dir_size(&dir);
    assert!((4096..1024 * 1024).contains(&bytes), "{bytes}");
    assert_eq!(clear_dir_contents(&dir), bytes);
    fs::remove_dir(dir)
}
