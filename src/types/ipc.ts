export type ThemeMode = "system" | "light" | "dark";

export type MountState =
  | "disconnected"
  | "connecting"
  | "mounted"
  | "unmountingOffline"
  | "reconnecting"
  | "authFailed";

export interface AppSettings {
  deviceId: string;
  deviceName: string;
  controlPort: number;
  autostart: boolean;
  minimizeToTray: boolean;
  autoCheckUpdates: boolean;
  theme: ThemeMode;
  language: string;
}

export interface LocalShareView {
  shareId: string;
  name: string;
  path: string;
  readOnly: boolean;
  enabled: boolean;
  running: boolean;
  sftpPort: number | null;
  error: string | null;
}

export interface RemoteShareView {
  shareId: string;
  name: string;
  readOnly: boolean;
  sftpPort: number;
  online: boolean;
}

export interface PeerView {
  deviceId: string;
  deviceName: string;
  ip: string;
  controlPort: number;
  online: boolean;
  isManual: boolean;
  lastSeenMs: number;
  shares: RemoteShareView[];
}

export interface MountStatusView {
  mountId: string;
  deviceId: string;
  deviceName: string;
  shareId: string;
  shareName: string;
  ip: string;
  controlPort: number;
  driveLetter: string;
  mountPath?: string | null;
  state: MountState;
  autoMount: boolean;
  isManual: boolean;
  hasSavedPassword: boolean;
  readOnly: boolean;
  speedBytesPerSec: number;
  error: string | null;
}

export interface LocalDriveInfo {
  letter: string;
  path: string;
  label: string;
  totalBytes: number;
  freeBytes: number;
  driveType: string;
}

export interface SystemStatus {
  platform: "windows" | "macos";
  mountBackend: "winfsp" | "nfsmount";
  defaultMountsRoot: string | null;
  appVersion: string;
  winfspInstalled: boolean;
  winfspVersion: string | null;
  rcloneAvailable: boolean;
  rcloneVersion: string | null;
  vfsCacheBytes: number;
  localIps: string[];
  controlPort: number;
  firewallRuleHint: string;
}

export interface AppStateSnapshot {
  settings: AppSettings;
  systemStatus: SystemStatus;
  localShares: LocalShareView[];
  peers: PeerView[];
  mounts: MountStatusView[];
}

export interface WinFspInstallProgress {
  stage: "downloading" | "installing" | "done" | "error" | string;
  progress: number;
  message: string;
}

export interface AddShareInput {
  name: string;
  path: string;
  password: string;
  readOnly: boolean;
}

export interface UpdateShareInput {
  shareId: string;
  name: string;
  password?: string | null;
  readOnly: boolean;
  enabled: boolean;
}

export interface MountShareInput {
  deviceId: string;
  deviceName: string;
  shareId: string;
  shareName: string;
  ip: string;
  controlPort: number;
  driveLetter: string;
  mountPath?: string | null;
  password: string;
  rememberPassword: boolean;
  autoMount: boolean;
  isManual: boolean;
  readOnly: boolean;
}

export interface UpdateSettingsInput {
  deviceName?: string;
  autostart?: boolean;
  minimizeToTray?: boolean;
  autoCheckUpdates?: boolean;
  theme?: ThemeMode;
  language?: string;
}

export interface UpdateCheckResult {
  hasUpdate: boolean;
  currentVersion: string;
  latestVersion: string;
  releaseName: string;
  releaseNotes: string;
  publishedAt: string | null;
  releaseUrl: string;
  assetName: string | null;
  assetSize: number | null;
  downloadUrl: string | null;
  sha256: string | null;
}

export interface UpdateProgress {
  stage: "downloading" | "verifying" | "installing" | "error" | string;
  percent: number;
  downloadedBytes: number;
  totalBytes: number;
  message: string;
}
