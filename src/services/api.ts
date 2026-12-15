import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import type {
  AddShareInput,
  AppSettings,
  AppStateSnapshot,
  LocalDriveInfo,
  LocalShareView,
  MountShareInput,
  MountStatusView,
  PeerView,
  SystemStatus,
  UpdateCheckResult,
  UpdateProgress,
  UpdateSettingsInput,
  UpdateShareInput,
  WinFspInstallProgress,
} from "../types/ipc";

const macPreview = /Macintosh|MacIntel/.test(navigator.userAgent + navigator.platform);
export const initialPlatform = {
  platform: macPreview ? "macos" : "windows",
  mountBackend: macPreview ? "nfsmount" : "winfsp",
  defaultMountsRoot: macPreview ? "~/MoMount" : null,
} as const;

export function mountLabel(mount: MountStatusView, isMac: boolean): string {
  return isMac ? mount.mountPath || mount.shareName : mount.driveLetter.replace(":", "").toUpperCase() + ":";
}

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export function extractErrorMessage(err: unknown): string {
  if (typeof err === "string") return err;
  if (err && typeof err === "object" && "message" in err) {
    return String((err as { message: unknown }).message);
  }
  return String(err ?? "Unknown error");
}

export function isInvalidPasswordError(err: unknown): boolean {
  const msg = extractErrorMessage(err).toUpperCase();
  return (
    msg.includes("INVALID_PASSWORD") ||
    msg.includes("INVALID PASSWORD") ||
    msg.includes("WRONG PASSWORD") ||
    msg.includes("AUTH_FAILED")
  );
}

export function isWinFspMissingError(err: unknown): boolean {
  const msg = extractErrorMessage(err).toUpperCase();
  return msg.includes("WINFSP_NOT_INSTALLED") || msg.includes("WINFSP");
}

export function localizeBackendError(err: unknown, locale: string): string {
  const raw = extractErrorMessage(err).trim();
  const upper = raw.toUpperCase();
  const isEn = locale.toLowerCase().startsWith("en");

  if (isInvalidPasswordError(raw)) {
    return isEn
      ? "Incorrect password. Please try again."
      : "密码错误，请重新输入";
  }
  if (isWinFspMissingError(raw)) {
    return isEn
      ? "WinFsp virtual filesystem driver is not installed."
      : "尚未安装 WinFsp 虚拟磁盘驱动";
  }
  if (upper.includes("MOUNT_PATH_IN_USE")) {
    return isEn ? "This folder is already mounted." : "该目录已被挂载";
  }
  if (upper.includes("MOUNT_PATH_NOT_EMPTY")) {
    return isEn ? "Choose an empty folder." : "请选择空目录";
  }
  if (upper.includes("INVALID_MOUNT_PATH")) {
    return isEn ? "Choose an absolute folder path without a symlink." : "请选择非符号链接的绝对目录";
  }
  if (upper.includes("DRIVE_IN_USE")) {
    return isEn
      ? "This drive letter is already in use. Please choose another."
      : "该盘符已被占用，请选择其他空闲盘符";
  }
  if (upper.includes("SHARE_OFFLINE")) {
    return isEn
      ? "This share is currently offline on the remote device."
      : "对方设备上的该共享目录当前已离线";
  }
  return raw || (isEn ? "Operation failed. Please try again." : "操作失败，请稍后重试");
}

// ============================================================================
// Browser Preview Mock Fallback (used ONLY when outside Tauri runtime)
// ============================================================================
const mockListeners = new Set<(snapshot: AppStateSnapshot) => void>();
const mockWinFspListeners = new Set<(p: WinFspInstallProgress) => void>();
const mockUpdateListeners = new Set<(p: UpdateProgress) => void>();

let mockState: AppStateSnapshot = {
  settings: {
    deviceId: "mock-local-pc-001",
    deviceName: "Workstation-Win11",
    controlPort: 45821,
    autostart: true,
    minimizeToTray: true,
    autoCheckUpdates: true,
    theme: "system",
    language: "zh-CN",
  },
  systemStatus: {
    ...initialPlatform,
    appVersion: "0.1.0",
    winfspInstalled: true,
    winfspVersion: "2.0.23075",
    rcloneAvailable: true,
    rcloneVersion: "v1.68.2",
    vfsCacheBytes: 148 * 1024 * 1024,
    localIps: ["192.168.1.42"],
    controlPort: 45821,
    firewallRuleHint: "UDP 45820, TCP 45821, TCP 45830-45899",
  },
  localShares: [
    {
      shareId: "share-local-1",
      name: "Projects",
      path: "D:\\Projects",
      readOnly: false,
      enabled: true,
      running: true,
      sftpPort: 45830,
      error: null,
    },
    {
      shareId: "share-local-2",
      name: "Media Archive",
      path: "E:\\Media",
      readOnly: true,
      enabled: false,
      running: false,
      sftpPort: null,
      error: null,
    },
  ],
  peers: [
    {
      deviceId: "peer-nas-01",
      deviceName: "LivingRoom-HTPC",
      ip: "192.168.1.88",
      controlPort: 45821,
      online: true,
      isManual: false,
      lastSeenMs: Date.now(),
      shares: [
        {
          shareId: "remote-movies",
          name: "4K 电影库",
          readOnly: true,
          sftpPort: 45830,
          online: true,
        },
        {
          shareId: "remote-drop",
          name: "家庭共享盘",
          readOnly: false,
          sftpPort: 45831,
          online: true,
        },
      ],
    },
    {
      deviceId: "peer-studio-02",
      deviceName: "Studio-RenderPC",
      ip: "100.64.0.15",
      controlPort: 45821,
      online: true,
      isManual: true,
      lastSeenMs: Date.now(),
      shares: [
        {
          shareId: "remote-assets",
          name: "素材盘 (NVMe)",
          readOnly: false,
          sftpPort: 45830,
          online: true,
        },
      ],
    },
  ],
  mounts: [
    {
      mountId: "mount-1",
      deviceId: "peer-nas-01",
      deviceName: "LivingRoom-HTPC",
      shareId: "remote-movies",
      shareName: "4K 电影库",
      ip: "192.168.1.88",
      controlPort: 45821,
      driveLetter: macPreview ? "" : "Z",
      mountPath: macPreview ? "~/MoMount/Movies" : null,
      state: "mounted",
      autoMount: true,
      isManual: false,
      hasSavedPassword: true,
      readOnly: true,
      speedBytesPerSec: 44_564_480,
      error: null,
    },
  ],
};

const mockDrives: LocalDriveInfo[] = [
  {
    letter: "C",
    path: "C:\\",
    label: "Windows",
    totalBytes: 512 * 1024 ** 3,
    freeBytes: 184 * 1024 ** 3,
    driveType: "Fixed",
  },
  {
    letter: "D",
    path: "D:\\",
    label: "Data",
    totalBytes: 2000 * 1024 ** 3,
    freeBytes: 912 * 1024 ** 3,
    driveType: "Fixed",
  },
  {
    letter: "E",
    path: "E:\\",
    label: "Media",
    totalBytes: 4000 * 1024 ** 3,
    freeBytes: 1450 * 1024 ** 3,
    driveType: "Fixed",
  },
];

function emitMockState() {
  const snapshot: AppStateSnapshot = JSON.parse(JSON.stringify(mockState));
  mockListeners.forEach((cb) => cb(snapshot));
}

function sleep(ms: number) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

// ============================================================================
// IPC API Wrapper
// ============================================================================

export const api = {
  async getAppState(): Promise<AppStateSnapshot> {
    if (isTauriRuntime()) {
      return invoke<AppStateSnapshot>("get_app_state");
    }
    return JSON.parse(JSON.stringify(mockState));
  },

  async getSystemStatus(): Promise<SystemStatus> {
    if (isTauriRuntime()) {
      return invoke<SystemStatus>("get_system_status");
    }
    return { ...mockState.systemStatus };
  },

  async installWinFsp(): Promise<void> {
    if (isTauriRuntime()) {
      return invoke<void>("install_winfsp");
    }
    const emit = (p: WinFspInstallProgress) =>
      mockWinFspListeners.forEach((cb) => cb(p));
    emit({ stage: "downloading", progress: 20, message: "Downloading WinFsp..." });
    await sleep(450);
    emit({ stage: "downloading", progress: 70, message: "Downloading WinFsp..." });
    await sleep(450);
    emit({ stage: "installing", progress: 90, message: "Installing driver..." });
    await sleep(500);
    mockState.systemStatus.winfspInstalled = true;
    mockState.systemStatus.winfspVersion = "2.0.23075";
    emit({ stage: "done", progress: 100, message: "WinFsp installed" });
    emitMockState();
  },

  async listLocalDrives(): Promise<LocalDriveInfo[]> {
    if (isTauriRuntime()) {
      return invoke<LocalDriveInfo[]>("list_local_drives");
    }
    return [...mockDrives];
  },

  async listFreeDriveLetters(): Promise<string[]> {
    if (isTauriRuntime()) {
      return invoke<string[]>("list_free_drive_letters");
    }
    const used = new Set([
      ...mockDrives.map((d) => d.letter.toUpperCase()),
      ...mockState.mounts
        .filter((m) => m.state === "mounted" || m.state === "connecting")
        .map((m) => m.driveLetter.toUpperCase()),
    ]);
    const letters: string[] = [];
    for (let code = 90; code >= 68; code -= 1) {
      const ch = String.fromCharCode(code);
      if (!used.has(ch)) letters.push(ch);
    }
    return letters;
  },

  async addLocalShare(input: AddShareInput): Promise<LocalShareView> {
    if (isTauriRuntime()) {
      return invoke<LocalShareView>("add_local_share", { input });
    }
    const created: LocalShareView = {
      shareId: `share-${Date.now()}`,
      name: input.name,
      path: input.path,
      readOnly: input.readOnly,
      enabled: true,
      running: true,
      sftpPort: 45830 + mockState.localShares.length,
      error: null,
    };
    mockState.localShares = [created, ...mockState.localShares];
    emitMockState();
    return created;
  },

  async updateLocalShare(input: UpdateShareInput): Promise<LocalShareView> {
    if (isTauriRuntime()) {
      return invoke<LocalShareView>("update_local_share", { input });
    }
    let updated: LocalShareView | null = null;
    mockState.localShares = mockState.localShares.map((s) => {
      if (s.shareId !== input.shareId) return s;
      updated = {
        ...s,
        name: input.name,
        readOnly: input.readOnly,
        enabled: input.enabled,
        running: input.enabled,
      };
      return updated;
    });
    emitMockState();
    if (!updated) throw new Error("Share not found");
    return updated;
  },

  async toggleLocalShare(
    shareId: string,
    enabled: boolean
  ): Promise<LocalShareView> {
    if (isTauriRuntime()) {
      return invoke<LocalShareView>("toggle_local_share", { shareId, enabled });
    }
    let updated: LocalShareView | null = null;
    mockState.localShares = mockState.localShares.map((s) => {
      if (s.shareId !== shareId) return s;
      updated = {
        ...s,
        enabled,
        running: enabled,
        sftpPort: enabled ? s.sftpPort ?? 45832 : null,
      };
      return updated;
    });
    emitMockState();
    if (!updated) throw new Error("Share not found");
    return updated;
  },

  async removeLocalShare(shareId: string): Promise<void> {
    if (isTauriRuntime()) {
      return invoke<void>("remove_local_share", { shareId });
    }
    mockState.localShares = mockState.localShares.filter(
      (s) => s.shareId !== shareId
    );
    emitMockState();
  },

  async refreshDiscovery(): Promise<void> {
    if (isTauriRuntime()) {
      return invoke<void>("refresh_discovery");
    }
    await sleep(300);
    emitMockState();
  },

  async addManualPeer(host: string, port?: number): Promise<PeerView> {
    if (isTauriRuntime()) {
      return invoke<PeerView>("add_manual_peer", {
        host,
        port: port ?? undefined,
      });
    }
    await sleep(400);
    const peer: PeerView = {
      deviceId: `peer-manual-${Date.now()}`,
      deviceName: `Peer-${host}`,
      ip: host,
      controlPort: port ?? 45821,
      online: true,
      isManual: true,
      lastSeenMs: Date.now(),
      shares: [
        {
          shareId: `share-${Date.now()}`,
          name: "Shared Disk",
          readOnly: false,
          sftpPort: 45830,
          online: true,
        },
      ],
    };
    mockState.peers = [...mockState.peers, peer];
    emitMockState();
    return peer;
  },

  async removeManualPeer(deviceId: string): Promise<void> {
    if (isTauriRuntime()) {
      return invoke<void>("remove_manual_peer", { deviceId });
    }
    mockState.peers = mockState.peers.filter((p) => p.deviceId !== deviceId);
    emitMockState();
  },

  async mountRemoteShare(input: MountShareInput): Promise<MountStatusView> {
    if (isTauriRuntime()) {
      return invoke<MountStatusView>("mount_remote_share", { input });
    }
    await sleep(400);
    if (!mockState.systemStatus.winfspInstalled) {
      throw new Error("WINFSP_NOT_INSTALLED");
    }
    if (input.password === "wrong") {
      throw new Error("INVALID_PASSWORD");
    }
    const mounted: MountStatusView = {
      mountId: `mount-${Date.now()}`,
      deviceId: input.deviceId,
      deviceName: input.deviceName,
      shareId: input.shareId,
      shareName: input.shareName,
      ip: input.ip,
      controlPort: input.controlPort,
      mountPath: input.mountPath,
      driveLetter: input.driveLetter.replace(":", "").toUpperCase(),
      state: "mounted",
      autoMount: input.autoMount,
      isManual: input.isManual,
      hasSavedPassword: input.rememberPassword,
      readOnly: input.readOnly,
      speedBytesPerSec: 0,
      error: null,
    };
    mockState.mounts = [
      mounted,
      ...mockState.mounts.filter(
        (m) => !(m.deviceId === input.deviceId && m.shareId === input.shareId)
      ),
    ];
    emitMockState();
    return mounted;
  },

  async unmountShare(mountId: string): Promise<void> {
    if (isTauriRuntime()) {
      return invoke<void>("unmount_share", { mountId });
    }
    mockState.mounts = mockState.mounts.map((m) =>
      m.mountId === mountId
        ? { ...m, state: "disconnected", speedBytesPerSec: 0 }
        : m
    );
    emitMockState();
  },

  async reconnectMount(
    mountId: string,
    password?: string
  ): Promise<MountStatusView> {
    if (isTauriRuntime()) {
      return invoke<MountStatusView>("reconnect_mount", {
        mountId,
        password: password ?? undefined,
      });
    }
    await sleep(350);
    if (password === "wrong") {
      throw new Error("INVALID_PASSWORD");
    }
    let updated: MountStatusView | null = null;
    mockState.mounts = mockState.mounts.map((m) => {
      if (m.mountId !== mountId) return m;
      updated = { ...m, state: "mounted", error: null };
      return updated;
    });
    emitMockState();
    if (!updated) throw new Error("Mount not found");
    return updated;
  },

  async removeSavedMount(mountId: string): Promise<void> {
    if (isTauriRuntime()) {
      return invoke<void>("remove_saved_mount", { mountId });
    }
    mockState.mounts = mockState.mounts.filter((m) => m.mountId !== mountId);
    emitMockState();
  },

  async openDriveInExplorer(driveLetter: string): Promise<void> {
    if (isTauriRuntime()) {
      return invoke<void>("open_drive_in_explorer", { driveLetter });
    }
  },

  async updateSettings(input: UpdateSettingsInput): Promise<AppSettings> {
    if (isTauriRuntime()) {
      return invoke<AppSettings>("update_settings", { input });
    }
    mockState.settings = {
      ...mockState.settings,
      ...(input.deviceName !== undefined ? { deviceName: input.deviceName } : {}),
      ...(input.autostart !== undefined ? { autostart: input.autostart } : {}),
      ...(input.minimizeToTray !== undefined
        ? { minimizeToTray: input.minimizeToTray }
        : {}),
      ...(input.autoCheckUpdates !== undefined
        ? { autoCheckUpdates: input.autoCheckUpdates }
        : {}),
      ...(input.theme !== undefined ? { theme: input.theme } : {}),
      ...(input.language !== undefined ? { language: input.language } : {}),
    };
    emitMockState();
    return { ...mockState.settings };
  },

  async clearVfsCache(): Promise<number> {
    if (isTauriRuntime()) {
      return invoke<number>("clear_vfs_cache");
    }
    const freed = mockState.systemStatus.vfsCacheBytes;
    mockState.systemStatus.vfsCacheBytes = 0;
    emitMockState();
    return freed;
  },

  async openFirewallHelper(): Promise<void> {
    if (isTauriRuntime()) {
      return invoke<void>("open_firewall_helper");
    }
  },

  async checkForUpdates(): Promise<UpdateCheckResult> {
    if (isTauriRuntime()) {
      return invoke<UpdateCheckResult>("check_for_updates");
    }
    await sleep(400);
    return {
      hasUpdate: false,
      currentVersion: mockState.systemStatus.appVersion,
      latestVersion: mockState.systemStatus.appVersion,
      releaseName: `v${mockState.systemStatus.appVersion}`,
      releaseNotes: "",
      publishedAt: null,
      releaseUrl: "https://github.com/mohen-ink/MoMount/releases",
      assetName: null,
      assetSize: null,
      downloadUrl: null,
      sha256: null,
    };
  },

  async downloadAndInstallUpdate(update: UpdateCheckResult): Promise<void> {
    if (isTauriRuntime()) {
      return invoke<void>("download_and_install_update", { update });
    }
    const emit = (p: UpdateProgress) =>
      mockUpdateListeners.forEach((cb) => cb(p));
    emit({
      stage: "downloading",
      percent: 35,
      downloadedBytes: 15_000_000,
      totalBytes: 42_000_000,
      message: "Downloading update...",
    });
    await sleep(500);
    emit({
      stage: "verifying",
      percent: 95,
      downloadedBytes: 42_000_000,
      totalBytes: 42_000_000,
      message: "Verifying checksum...",
    });
    await sleep(400);
    emit({
      stage: "installing",
      percent: 100,
      downloadedBytes: 42_000_000,
      totalBytes: 42_000_000,
      message: "Installing update...",
    });
  },

  async onUpdateProgress(
    handler: (progress: UpdateProgress) => void
  ): Promise<UnlistenFn> {
    if (isTauriRuntime()) {
      return listen<UpdateProgress>("momount://update-progress", (event) => {
        handler(event.payload);
      });
    }
    mockUpdateListeners.add(handler);
    return () => {
      mockUpdateListeners.delete(handler);
    };
  },

  async openExternalUrl(url: string): Promise<void> {
    if (isTauriRuntime()) {
      return invoke<void>("open_external_url", { url });
    }
    window.open(url, "_blank", "noopener,noreferrer");
  },

  async syncWindowTheme(dark: boolean): Promise<void> {
    if (isTauriRuntime()) {
      await invoke<void>("sync_window_theme", { dark }).catch(() => {});
    }
  },

  async pickDirectory(): Promise<string | null> {
    if (isTauriRuntime()) {
      const selected = await openDialog({
        directory: true,
        multiple: false,
      });
      return typeof selected === "string" ? selected : null;
    }
    return macPreview ? "/Users/Shared/Folder" : "D:\\SharedFolder";
  },

  async onStateChanged(
    handler: (snapshot: AppStateSnapshot) => void
  ): Promise<UnlistenFn> {
    if (isTauriRuntime()) {
      return listen<AppStateSnapshot>("momount://state-changed", (event) => {
        handler(event.payload);
      });
    }
    mockListeners.add(handler);
    return () => {
      mockListeners.delete(handler);
    };
  },

  async onWinFspInstallProgress(
    handler: (progress: WinFspInstallProgress) => void
  ): Promise<UnlistenFn> {
    if (isTauriRuntime()) {
      return listen<WinFspInstallProgress>(
        "momount://winfsp-install-progress",
        (event) => {
          handler(event.payload);
        }
      );
    }
    mockWinFspListeners.add(handler);
    return () => {
      mockWinFspListeners.delete(handler);
    };
  },

  async onDragDrop(callbacks: {
    onEnter?: () => void;
    onLeave?: () => void;
    onDrop: (paths: string[]) => void;
  }): Promise<UnlistenFn> {
    if (!isTauriRuntime()) {
      return () => {};
    }
    const webview = getCurrentWebview();
    return webview.onDragDropEvent((event) => {
      const payload = event.payload;
      if (payload.type === "enter" || payload.type === "over") {
        callbacks.onEnter?.();
      } else if (payload.type === "leave") {
        callbacks.onLeave?.();
      } else if (payload.type === "drop") {
        callbacks.onLeave?.();
        if (payload.paths && payload.paths.length > 0) {
          callbacks.onDrop(payload.paths);
        }
      }
    });
  },
};
