import { useEffect, useState } from "react";
import {
  Check,
  Monitor,
  Sun,
  Moon,
  Shield,
  HardDrive,
  Cpu,
  Trash2,
  RefreshCw,
  Download,
  Copy,
  Network,
  Sparkles,
  ExternalLink,
  ArrowDownCircle,
} from "lucide-react";
import { useI18n, formatBytes } from "../i18n";
import { api, extractErrorMessage } from "../services/api";
import type {
  AppSettings,
  SystemStatus,
  ThemeMode,
  UpdateCheckResult,
} from "../types/ipc";
import type { ToastType } from "../components/Toast";

const GITHUB_REPO_URL = "https://github.com/mohen-ink/MoMount";

interface SettingsPageProps {
  settings: AppSettings;
  systemStatus: SystemStatus;
  availableUpdate: UpdateCheckResult | null;
  checkingUpdate: boolean;
  onCheckForUpdates: (silent?: boolean) => Promise<void>;
  onOpenUpdateModal: () => void;
  onOpenWinFspModal: () => void;
  onToast: (type: ToastType, message: string) => void;
  onRefreshState: () => Promise<void>;
}

export function SettingsPage({
  settings,
  systemStatus,
  availableUpdate,
  checkingUpdate,
  onCheckForUpdates,
  onOpenUpdateModal,
  onOpenWinFspModal,
  onToast,
  onRefreshState,
}: SettingsPageProps) {
  const { t, fmt } = useI18n();
  const [deviceName, setDeviceName] = useState(settings.deviceName);
  const [savingName, setSavingName] = useState(false);
  const [savedNameTick, setSavedNameTick] = useState(false);
  const [rechecking, setRechecking] = useState(false);
  const [clearingCache, setClearingCache] = useState(false);
  const isMac = systemStatus.platform === "macos";
  const [openingFirewall, setOpeningFirewall] = useState(false);
  const [copiedIp, setCopiedIp] = useState<string | null>(null);

  useEffect(() => {
    setDeviceName(settings.deviceName);
  }, [settings.deviceName]);

  const handleSaveDeviceName = async () => {
    const trimmed = deviceName.trim();
    if (!trimmed || trimmed === settings.deviceName) return;
    setSavingName(true);
    try {
      await api.updateSettings({ deviceName: trimmed });
      await onRefreshState();
      setSavedNameTick(true);
      setTimeout(() => setSavedNameTick(false), 1800);
    } catch (err) {
      onToast("error", extractErrorMessage(err));
    } finally {
      setSavingName(false);
    }
  };

  const handleToggle = async (
    field: "autostart" | "minimizeToTray" | "autoCheckUpdates",
    value: boolean
  ) => {
    try {
      await api.updateSettings({ [field]: value });
      await onRefreshState();
    } catch (err) {
      onToast("error", extractErrorMessage(err));
    }
  };

  const handleThemeChange = async (theme: ThemeMode) => {
    try {
      await api.updateSettings({ theme });
      await onRefreshState();
    } catch (err) {
      onToast("error", extractErrorMessage(err));
    }
  };

  const handleLanguageChange = async (language: string) => {
    try {
      await api.updateSettings({ language });
      await onRefreshState();
    } catch (err) {
      onToast("error", extractErrorMessage(err));
    }
  };

  const handleRecheck = async () => {
    setRechecking(true);
    try {
      await api.getSystemStatus();
      await onRefreshState();
    } catch (err) {
      onToast("error", extractErrorMessage(err));
    } finally {
      setTimeout(() => setRechecking(false), 350);
    }
  };

  const handleClearCache = async () => {
    setClearingCache(true);
    try {
      const freed = await api.clearVfsCache();
      await onRefreshState();
      onToast(
        "success",
        fmt(t.settings.diagnostics.cacheCleared, { size: formatBytes(freed) })
      );
    } catch (err) {
      onToast("error", extractErrorMessage(err));
    } finally {
      setClearingCache(false);
    }
  };

  const handleFirewallHelper = async () => {
    setOpeningFirewall(true);
    try {
      await api.openFirewallHelper();
      onToast("success", t.settings.diagnostics.firewallSuccess);
    } catch (err) {
      onToast("error", extractErrorMessage(err));
    } finally {
      setOpeningFirewall(false);
    }
  };

  const handleCopyIp = async (ip: string) => {
    try {
      await navigator.clipboard.writeText(ip);
      setCopiedIp(ip);
      setTimeout(() => setCopiedIp(null), 1500);
    } catch {
      // ignore clipboard denial
    }
  };

  const themeOptions: Array<{
    value: ThemeMode;
    label: string;
    icon: typeof Monitor;
  }> = [
    { value: "system", label: t.settings.appearance.themeSystem, icon: Monitor },
    { value: "light", label: t.settings.appearance.themeLight, icon: Sun },
    { value: "dark", label: t.settings.appearance.themeDark, icon: Moon },
  ];

  const isNameDirty =
    deviceName.trim().length > 0 && deviceName.trim() !== settings.deviceName;

  return (
    <div className="space-y-6 pb-4">
      <div>
        <h1 className="text-xl font-semibold tracking-tight text-slate-900 dark:text-white">
          {t.settings.title}
        </h1>
        <p className="mt-1 text-xs text-slate-500 dark:text-slate-400">
          {t.settings.subtitle}
        </p>
      </div>

      {/* General Settings */}
      <section className="space-y-2.5">
        <h2 className="text-xs font-semibold tracking-wider text-slate-500 uppercase dark:text-slate-400">
          {t.settings.general.title}
        </h2>
        <div className="divide-y divide-slate-100 rounded-2xl border border-slate-200/85 bg-white shadow-2xs dark:divide-white/[0.06] dark:border-white/[0.08] dark:bg-[#191C23]">
          {/* Device Name */}
          <div className="flex flex-col gap-3 p-4 sm:flex-row sm:items-center sm:justify-between">
            <div className="min-w-0">
              <div className="text-[13.5px] font-medium text-slate-900 dark:text-white">
                {t.settings.general.deviceName}
              </div>
              <div className="mt-0.5 text-xs text-slate-500 dark:text-slate-400">
                {t.settings.general.deviceNameDesc}
              </div>
            </div>
            <div className="flex items-center gap-2">
              <input
                type="text"
                value={deviceName}
                onChange={(e) => setDeviceName(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") handleSaveDeviceName();
                }}
                placeholder={t.settings.general.deviceNamePlaceholder}
                className="w-48 rounded-xl border border-slate-200 bg-[#F6F7F9] px-3 py-1.5 text-xs font-medium text-slate-900 focus:border-teal-500 focus:bg-white focus:ring-2 focus:ring-teal-500/20 focus:outline-none dark:border-white/10 dark:bg-[#13161C] dark:text-white dark:focus:border-teal-400"
              />
              <button
                type="button"
                disabled={!isNameDirty || savingName}
                onClick={handleSaveDeviceName}
                className="inline-flex min-w-[68px] items-center justify-center gap-1 rounded-xl bg-teal-600 px-3 py-1.5 text-xs font-semibold text-white transition-colors hover:bg-teal-700 disabled:bg-slate-200 disabled:text-slate-400 dark:bg-teal-500 dark:text-slate-950 dark:hover:bg-teal-400 dark:disabled:bg-white/[0.07] dark:disabled:text-slate-500"
              >
                {savedNameTick ? (
                  <>
                    <Check className="h-3.5 w-3.5" />
                    {t.common.saved}
                  </>
                ) : savingName ? (
                  t.common.saving
                ) : (
                  t.common.save
                )}
              </button>
            </div>
          </div>

          {/* Boot Autostart */}
          <div className="flex items-center justify-between gap-4 p-4">
            <div className="min-w-0">
              <div className="text-[13.5px] font-medium text-slate-900 dark:text-white">
                {t.settings.general.autostart}
              </div>
              <div className="mt-0.5 text-xs text-slate-500 dark:text-slate-400">
                {t.settings.general.autostartDesc}
              </div>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={settings.autostart}
              onClick={() => handleToggle("autostart", !settings.autostart)}
              className={`relative inline-flex h-6 w-11 shrink-0 cursor-pointer items-center rounded-full transition-colors ${
                settings.autostart
                  ? "bg-teal-600 dark:bg-teal-500"
                  : "bg-slate-300 dark:bg-white/15"
              }`}
            >
              <span
                className={`inline-block h-4.5 w-4.5 transform rounded-full bg-white shadow-xs transition-transform ${
                  settings.autostart ? "translate-x-[22px]" : "translate-x-[3px]"
                }`}
              />
            </button>
          </div>

          {/* Close to tray */}
          <div className="flex items-center justify-between gap-4 p-4">
            <div className="min-w-0">
              <div className="text-[13.5px] font-medium text-slate-900 dark:text-white">
                {t.settings.general.minimizeToTray}
              </div>
              <div className="mt-0.5 text-xs text-slate-500 dark:text-slate-400">
                {t.settings.general.minimizeToTrayDesc}
              </div>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={settings.minimizeToTray}
              onClick={() =>
                handleToggle("minimizeToTray", !settings.minimizeToTray)
              }
              className={`relative inline-flex h-6 w-11 shrink-0 cursor-pointer items-center rounded-full transition-colors ${
                settings.minimizeToTray
                  ? "bg-teal-600 dark:bg-teal-500"
                  : "bg-slate-300 dark:bg-white/15"
              }`}
            >
              <span
                className={`inline-block h-4.5 w-4.5 transform rounded-full bg-white shadow-xs transition-transform ${
                  settings.minimizeToTray
                    ? "translate-x-[22px]"
                    : "translate-x-[3px]"
                }`}
              />
            </button>
          </div>
        </div>
      </section>

      {/* Appearance & Language */}
      <section className="space-y-2.5">
        <h2 className="text-xs font-semibold tracking-wider text-slate-500 uppercase dark:text-slate-400">
          {t.settings.appearance.title}
        </h2>
        <div className="divide-y divide-slate-100 rounded-2xl border border-slate-200/85 bg-white shadow-2xs dark:divide-white/[0.06] dark:border-white/[0.08] dark:bg-[#191C23]">
          {/* Theme selector */}
          <div className="flex flex-col gap-3 p-4 sm:flex-row sm:items-center sm:justify-between">
            <div className="text-[13.5px] font-medium text-slate-900 dark:text-white">
              {t.settings.appearance.theme}
            </div>
            <div className="inline-flex rounded-xl border border-slate-200/80 bg-[#F6F7F9] p-1 dark:border-white/[0.07] dark:bg-[#13161C]">
              {themeOptions.map((opt) => {
                const Icon = opt.icon;
                const active = settings.theme === opt.value;
                return (
                  <button
                    key={opt.value}
                    type="button"
                    onClick={() => handleThemeChange(opt.value)}
                    className={`inline-flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-medium transition-all ${
                      active
                        ? "bg-white text-teal-700 shadow-xs dark:bg-[#222631] dark:text-teal-300"
                        : "text-slate-600 hover:text-slate-900 dark:text-slate-400 dark:hover:text-slate-200"
                    }`}
                  >
                    <Icon className="h-3.5 w-3.5" />
                    {opt.label}
                  </button>
                );
              })}
            </div>
          </div>

          {/* Language selector */}
          <div className="flex flex-col gap-3 p-4 sm:flex-row sm:items-center sm:justify-between">
            <div className="text-[13.5px] font-medium text-slate-900 dark:text-white">
              {t.settings.appearance.language}
            </div>
            <div className="inline-flex rounded-xl border border-slate-200/80 bg-[#F6F7F9] p-1 dark:border-white/[0.07] dark:bg-[#13161C]">
              {[
                { code: "zh-CN", label: t.settings.appearance.langZh },
                { code: "en-US", label: t.settings.appearance.langEn },
              ].map((lang) => {
                const active = settings.language
                  .toLowerCase()
                  .startsWith(lang.code.slice(0, 2).toLowerCase());
                return (
                  <button
                    key={lang.code}
                    type="button"
                    onClick={() => handleLanguageChange(lang.code)}
                    className={`rounded-lg px-3.5 py-1.5 text-xs font-medium transition-all ${
                      active
                        ? "bg-white text-teal-700 shadow-xs dark:bg-[#222631] dark:text-teal-300"
                        : "text-slate-600 hover:text-slate-900 dark:text-slate-400 dark:hover:text-slate-200"
                    }`}
                  >
                    {lang.label}
                  </button>
                );
              })}
            </div>
          </div>
        </div>
      </section>

      {/* Environment & Diagnostics */}
      <section className="space-y-2.5">
        <h2 className="text-xs font-semibold tracking-wider text-slate-500 uppercase dark:text-slate-400">
          {t.settings.diagnostics.title}
        </h2>
        <div className="divide-y divide-slate-100 rounded-2xl border border-slate-200/85 bg-white shadow-2xs dark:divide-white/[0.06] dark:border-white/[0.08] dark:bg-[#191C23]">
          {isMac ? (
            <div className="flex items-center gap-3 p-4 text-[13.5px] font-medium">
              <HardDrive className="h-4.5 w-4.5" />
              {t.settings.diagnostics.nfsEngine}
            </div>
          ) : (
          <div className="flex flex-wrap items-center justify-between gap-3 p-4">
            <div className="flex items-center gap-3">
              <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-slate-100 text-slate-600 dark:bg-white/[0.06] dark:text-slate-300">
                <HardDrive className="h-4.5 w-4.5" />
              </div>
              <div>
                <div className="flex items-center gap-2 text-[13.5px] font-medium text-slate-900 dark:text-white">
                  {t.settings.diagnostics.winfsp}
                  <span
                    className={`rounded-full px-2 py-0.5 text-[11px] font-medium ${
                      systemStatus.winfspInstalled
                        ? "bg-emerald-500/12 text-emerald-700 dark:bg-emerald-400/15 dark:text-emerald-300"
                        : "bg-amber-500/14 text-amber-700 dark:bg-amber-400/15 dark:text-amber-300"
                    }`}
                  >
                    {systemStatus.winfspInstalled
                      ? `${t.settings.diagnostics.winfspInstalled}${
                          systemStatus.winfspVersion
                            ? ` · ${systemStatus.winfspVersion}`
                            : ""
                        }`
                      : t.settings.diagnostics.winfspNotInstalled}
                  </span>
                </div>
              </div>
            </div>

            <div className="flex items-center gap-2">
              <button
                type="button"
                disabled={rechecking}
                onClick={handleRecheck}
                className="inline-flex items-center gap-1.5 rounded-xl border border-slate-200 bg-white px-3 py-1.5 text-xs font-medium text-slate-700 transition-colors hover:bg-slate-50 dark:border-white/10 dark:bg-white/[0.04] dark:text-slate-200 dark:hover:bg-white/[0.08]"
              >
                <RefreshCw
                  className={`h-3.5 w-3.5 ${rechecking ? "animate-spin" : ""}`}
                />
                {t.settings.diagnostics.recheck}
              </button>
              {!systemStatus.winfspInstalled && (
                <button
                  type="button"
                  onClick={onOpenWinFspModal}
                  className="inline-flex items-center gap-1.5 rounded-xl bg-teal-600 px-3 py-1.5 text-xs font-semibold text-white transition-colors hover:bg-teal-700 dark:bg-teal-500 dark:text-slate-950 dark:hover:bg-teal-400"
                >
                  <Download className="h-3.5 w-3.5" />
                  {t.settings.diagnostics.installOrFix}
                </button>
              )}
            </div>
          </div>
          )}

          {/* Rclone Sidecar Status */}
          <div className="flex flex-wrap items-center justify-between gap-3 p-4">
            <div className="flex items-center gap-3">
              <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-slate-100 text-slate-600 dark:bg-white/[0.06] dark:text-slate-300">
                <Cpu className="h-4.5 w-4.5" />
              </div>
              <div>
                <div className="flex items-center gap-2 text-[13.5px] font-medium text-slate-900 dark:text-white">
                  {t.settings.diagnostics.rclone}
                  <span
                    className={`rounded-full px-2 py-0.5 text-[11px] font-medium ${
                      systemStatus.rcloneAvailable
                        ? "bg-emerald-500/12 text-emerald-700 dark:bg-emerald-400/15 dark:text-emerald-300"
                        : "bg-rose-500/12 text-rose-700 dark:bg-rose-400/15 dark:text-rose-300"
                    }`}
                  >
                    {systemStatus.rcloneAvailable
                      ? `${t.settings.diagnostics.rcloneReady}${
                          systemStatus.rcloneVersion
                            ? ` · ${systemStatus.rcloneVersion}`
                            : ""
                        }`
                      : t.settings.diagnostics.rcloneMissing}
                  </span>
                </div>
              </div>
            </div>
          </div>

          {/* VFS Write Cache */}
          <div className="flex flex-wrap items-center justify-between gap-3 p-4">
            <div className="flex items-center gap-3">
              <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-slate-100 text-slate-600 dark:bg-white/[0.06] dark:text-slate-300">
                <Trash2 className="h-4.5 w-4.5" />
              </div>
              <div>
                <div className="flex items-center gap-2 text-[13.5px] font-medium text-slate-900 dark:text-white">
                  {t.settings.diagnostics.vfsCache}
                  <span className="tabular-nums rounded-md bg-slate-100 px-2 py-0.5 text-[11.5px] font-semibold text-slate-700 dark:bg-white/[0.08] dark:text-slate-200">
                    {formatBytes(systemStatus.vfsCacheBytes)}
                  </span>
                </div>
                <div className="mt-0.5 text-xs text-slate-500 dark:text-slate-400">
                  {t.settings.diagnostics.vfsCacheDesc}
                </div>
              </div>
            </div>

            <button
              type="button"
              disabled={clearingCache}
              onClick={handleClearCache}
              className="inline-flex items-center gap-1.5 rounded-xl border border-slate-200 bg-white px-3 py-1.5 text-xs font-medium text-slate-700 transition-colors hover:bg-slate-50 disabled:opacity-50 dark:border-white/10 dark:bg-white/[0.04] dark:text-slate-200 dark:hover:bg-white/[0.08]"
            >
              <Trash2 className="h-3.5 w-3.5" />
              {clearingCache
                ? t.settings.diagnostics.clearing
                : t.settings.diagnostics.clearCache}
            </button>
          </div>

          {/* Windows Firewall Helper */}
          <div className="flex flex-wrap items-center justify-between gap-3 p-4">
            <div className="flex min-w-0 flex-1 items-start gap-3">
              <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-slate-100 text-slate-600 dark:bg-white/[0.06] dark:text-slate-300">
                <Shield className="h-4.5 w-4.5" />
              </div>
              <div className="min-w-0">
                <div className="text-[13.5px] font-medium text-slate-900 dark:text-white">
                  {isMac ? t.settings.diagnostics.ports : t.settings.diagnostics.firewall}
                </div>
                <div className="mt-0.5 text-xs text-slate-500 dark:text-slate-400">
                  {fmt(t.settings.diagnostics.firewallDesc, {
                    port: systemStatus.controlPort || settings.controlPort,
                  })}
                </div>
              </div>
            </div>

            {!isMac && <button
              type="button"
              disabled={openingFirewall}
              onClick={handleFirewallHelper}
              className="inline-flex shrink-0 items-center gap-1.5 rounded-xl border border-slate-200 bg-white px-3 py-1.5 text-xs font-medium text-slate-700 transition-colors hover:bg-slate-50 disabled:opacity-50 dark:border-white/10 dark:bg-white/[0.04] dark:text-slate-200 dark:hover:bg-white/[0.08]"
            >
              <Shield className="h-3.5 w-3.5 text-teal-600 dark:text-teal-400" />
              {t.settings.diagnostics.firewallBtn}
            </button>}
          </div>

          {/* Local IP addresses */}
          {systemStatus.localIps.length > 0 && (
            <div className="flex flex-wrap items-center justify-between gap-3 p-4">
              <div className="flex items-center gap-3">
                <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-slate-100 text-slate-600 dark:bg-white/[0.06] dark:text-slate-300">
                  <Network className="h-4.5 w-4.5" />
                </div>
                <div className="text-[13.5px] font-medium text-slate-900 dark:text-white">
                  {t.settings.diagnostics.localIps}
                </div>
              </div>
              <div className="flex flex-wrap items-center gap-1.5">
                {systemStatus.localIps.map((ip) => (
                  <button
                    key={ip}
                    type="button"
                    onClick={() => handleCopyIp(ip)}
                    className="tabular-nums inline-flex items-center gap-1.5 rounded-lg border border-slate-200/80 bg-[#F6F7F9] px-2.5 py-1 text-xs font-medium text-slate-700 transition-colors hover:border-teal-500/40 hover:text-teal-700 dark:border-white/10 dark:bg-[#13161C] dark:text-slate-300 dark:hover:text-teal-300"
                  >
                    {ip}
                    {copiedIp === ip ? (
                      <Check className="h-3 w-3 text-emerald-500" />
                    ) : (
                      <Copy className="h-3 w-3 opacity-50" />
                    )}
                  </button>
                ))}
              </div>
            </div>
          )}
        </div>
      </section>

      {/* About & GitHub Auto-Update */}
      <section className="space-y-2.5">
        <h2 className="text-xs font-semibold tracking-wider text-slate-500 uppercase dark:text-slate-400">
          {t.settings.updates.title}
        </h2>
        <div className="divide-y divide-slate-100 rounded-2xl border border-slate-200/85 bg-white shadow-2xs dark:divide-white/[0.06] dark:border-white/[0.08] dark:bg-[#191C23]">
          {/* Version & Check for updates */}
          <div className="flex flex-wrap items-center justify-between gap-3 p-4">
            <div className="flex items-center gap-3">
              <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-teal-500/10 text-teal-600 dark:bg-teal-400/12 dark:text-teal-400">
                <Sparkles className="h-4.5 w-4.5" />
              </div>
              <div>
                <div className="flex flex-wrap items-center gap-2 text-[13.5px] font-medium text-slate-900 dark:text-white">
                  <span>{t.app.name}</span>
                  <span className="tabular-nums rounded-md bg-slate-100 px-2 py-0.5 text-[11px] font-semibold text-slate-700 dark:bg-white/[0.08] dark:text-slate-200">
                    v{systemStatus.appVersion}
                  </span>
                  {availableUpdate?.hasUpdate && (
                    <span className="rounded-full bg-teal-500/12 px-2 py-0.5 text-[11px] font-medium text-teal-700 dark:bg-teal-400/15 dark:text-teal-300">
                      {fmt(t.settings.updates.newVersionFound, {
                        version: availableUpdate.latestVersion,
                      })}
                    </span>
                  )}
                </div>
                <div className="mt-0.5 text-xs text-slate-500 dark:text-slate-400">
                  {t.settings.updates.repoDesc}
                </div>
              </div>
            </div>

            <div className="flex flex-wrap items-center gap-2">
              <button
                type="button"
                onClick={() => api.openExternalUrl(GITHUB_REPO_URL).catch(() => {})}
                className="inline-flex items-center gap-1.5 rounded-xl border border-slate-200 bg-white px-3 py-1.5 text-xs font-medium text-slate-700 transition-colors hover:bg-slate-50 dark:border-white/10 dark:bg-white/[0.04] dark:text-slate-200 dark:hover:bg-white/[0.08]"
              >
                <ExternalLink className="h-3.5 w-3.5" />
                {t.settings.updates.openRepo}
              </button>

              {availableUpdate?.hasUpdate ? (
                <button
                  type="button"
                  onClick={onOpenUpdateModal}
                  className="inline-flex items-center gap-1.5 rounded-xl bg-teal-600 px-3 py-1.5 text-xs font-semibold text-white transition-colors hover:bg-teal-700 dark:bg-teal-500 dark:text-slate-950 dark:hover:bg-teal-400"
                >
                  <ArrowDownCircle className="h-3.5 w-3.5" />
                  {fmt(t.settings.updates.updateAvailableBtn, {
                    version: availableUpdate.latestVersion,
                  })}
                </button>
              ) : (
                <button
                  type="button"
                  disabled={checkingUpdate}
                  onClick={() => onCheckForUpdates(false)}
                  className="inline-flex items-center gap-1.5 rounded-xl border border-slate-200 bg-white px-3 py-1.5 text-xs font-medium text-slate-700 transition-colors hover:bg-slate-50 disabled:opacity-50 dark:border-white/10 dark:bg-white/[0.04] dark:text-slate-200 dark:hover:bg-white/[0.08]"
                >
                  <RefreshCw
                    className={`h-3.5 w-3.5 ${checkingUpdate ? "animate-spin" : ""}`}
                  />
                  {checkingUpdate
                    ? t.settings.updates.checking
                    : t.settings.updates.checkBtn}
                </button>
              )}
            </div>
          </div>

          {/* Auto check on startup toggle */}
          <div className="flex items-center justify-between gap-4 p-4">
            <div className="min-w-0">
              <div className="text-[13.5px] font-medium text-slate-900 dark:text-white">
                {t.settings.updates.autoCheck}
              </div>
              <div className="mt-0.5 text-xs text-slate-500 dark:text-slate-400">
                {t.settings.updates.autoCheckDesc}
              </div>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={settings.autoCheckUpdates}
              onClick={() =>
                handleToggle("autoCheckUpdates", !settings.autoCheckUpdates)
              }
              className={`relative inline-flex h-6 w-11 shrink-0 cursor-pointer items-center rounded-full transition-colors ${
                settings.autoCheckUpdates
                  ? "bg-teal-600 dark:bg-teal-500"
                  : "bg-slate-300 dark:bg-white/15"
              }`}
            >
              <span
                className={`inline-block h-4.5 w-4.5 transform rounded-full bg-white shadow-xs transition-transform ${
                  settings.autoCheckUpdates
                    ? "translate-x-[22px]"
                    : "translate-x-[3px]"
                }`}
              />
            </button>
          </div>
        </div>
      </section>
    </div>
  );
}
