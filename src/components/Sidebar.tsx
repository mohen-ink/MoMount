import {
  Radar,
  FolderUp,
  Settings,
  Laptop,
  CheckCircle2,
  AlertTriangle,
  ArrowDownCircle,
} from "lucide-react";
import { useI18n } from "../i18n";
import type { AppSettings, SystemStatus, UpdateCheckResult } from "../types/ipc";

export type NavTab = "discover" | "shares" | "settings";

interface SidebarProps {
  activeTab: NavTab;
  onSelectTab: (tab: NavTab) => void;
  mountedCount: number;
  activeSharesCount: number;
  settings: AppSettings;
  systemStatus: SystemStatus;
  availableUpdate: UpdateCheckResult | null;
  onOpenWinFspModal: () => void;
  onOpenUpdateModal: () => void;
}

export function Sidebar({
  activeTab,
  onSelectTab,
  mountedCount,
  activeSharesCount,
  settings,
  systemStatus,
  availableUpdate,
  onOpenWinFspModal,
  onOpenUpdateModal,
}: SidebarProps) {
  const { t, fmt } = useI18n();

  const navItems: Array<{
    id: NavTab;
    label: string;
    icon: typeof Radar;
    badge?: number;
    hasDot?: boolean;
  }> = [
    {
      id: "discover",
      label: t.nav.discover,
      icon: Radar,
      badge: mountedCount > 0 ? mountedCount : undefined,
    },
    {
      id: "shares",
      label: t.nav.shares,
      icon: FolderUp,
      badge: activeSharesCount > 0 ? activeSharesCount : undefined,
    },
    {
      id: "settings",
      label: t.nav.settings,
      icon: Settings,
      hasDot: Boolean(availableUpdate?.hasUpdate),
    },
  ];

  const primaryIp = systemStatus.localIps[0] ?? t.sidebar.noIp;

  return (
    <aside className="flex h-full w-[224px] shrink-0 flex-col border-r border-teal-950/[0.06] bg-[#EAF4F1] px-3 pb-4 dark:border-white/[0.06] dark:bg-[#141C1E]">
      {/* LocalSend-inspired clean typographic wordmark (no icon, draggable) */}
      <div
        data-tauri-drag-region
        className={`flex items-center justify-center pb-7 select-none ${systemStatus.platform === "macos" ? "pt-12" : "pt-9"}`}
      >
        <span
          data-tauri-drag-region
          className="text-[28px] leading-none font-bold tracking-[-0.025em] text-slate-900 dark:text-slate-50"
        >
          {t.app.name}
        </span>
      </div>

      {/* Navigation in LocalSend pill-icon style */}
      <nav className="flex flex-1 flex-col gap-1.5" aria-label="Main navigation">
        {navItems.map((item) => {
          const Icon = item.icon;
          const active = activeTab === item.id;
          return (
            <button
              key={item.id}
              type="button"
              onClick={() => onSelectTab(item.id)}
              className="group flex w-full items-center gap-3 rounded-2xl px-1.5 py-1.5 text-left transition-colors"
            >
              <span
                className={`relative flex h-9 w-14 shrink-0 items-center justify-center rounded-full transition-colors ${
                  active
                    ? "bg-[#CBE5DF] text-teal-950 dark:bg-teal-400/22 dark:text-teal-200"
                    : "bg-transparent text-slate-700 group-hover:bg-teal-950/[0.06] dark:text-slate-300 dark:group-hover:bg-white/[0.07]"
                }`}
              >
                <Icon
                  className="h-[19px] w-[19px]"
                  strokeWidth={active ? 2.2 : 1.9}
                />
                {item.hasDot && (
                  <span className="absolute top-1.5 right-3 h-2 w-2 rounded-full bg-teal-600 ring-2 ring-[#EAF4F1] dark:bg-teal-400 dark:ring-[#141C1E]" />
                )}
              </span>

              <span
                className={`flex-1 truncate text-[14px] transition-colors ${
                  active
                    ? "font-semibold text-slate-900 dark:text-white"
                    : "font-medium text-slate-700 group-hover:text-slate-950 dark:text-slate-300 dark:group-hover:text-white"
                }`}
              >
                {item.label}
              </span>

              {item.badge !== undefined && (
                <span
                  className={`tabular-nums mr-1.5 rounded-full px-2 py-0.5 text-[11px] font-semibold transition-colors ${
                    active
                      ? "bg-teal-700 text-white dark:bg-teal-400 dark:text-slate-950"
                      : "bg-teal-950/[0.09] text-teal-950 dark:bg-white/10 dark:text-slate-200"
                  }`}
                >
                  {item.badge}
                </span>
              )}
            </button>
          );
        })}
      </nav>

      {/* Optional compact update pill when a new GitHub release is available */}
      {availableUpdate?.hasUpdate && (
        <button
          type="button"
          onClick={onOpenUpdateModal}
          className="mb-2.5 flex w-full items-center justify-between gap-2 rounded-2xl border border-teal-600/20 bg-teal-600/12 px-3 py-2 text-left text-xs font-medium text-teal-900 transition-colors hover:bg-teal-600/18 dark:border-teal-400/20 dark:bg-teal-400/14 dark:text-teal-200 dark:hover:bg-teal-400/22"
        >
          <span className="flex min-w-0 items-center gap-2">
            <ArrowDownCircle className="h-4 w-4 shrink-0 text-teal-700 dark:text-teal-300" />
            <span className="truncate font-semibold">
              {fmt(t.sidebar.newVersion, {
                version: availableUpdate.latestVersion,
              })}
            </span>
          </span>
          <span className="shrink-0 text-[11px] font-semibold text-teal-700 dark:text-teal-300">
            {t.sidebar.clickToUpdate}
          </span>
        </button>
      )}

      {/* Bottom local device identity card */}
      <div className="rounded-2xl border border-teal-950/[0.07] bg-white/70 p-3 backdrop-blur-xs dark:border-white/[0.06] dark:bg-white/[0.04]">
        <div className="flex items-center gap-2.5">
          <div className="flex h-7 w-7 shrink-0 items-center justify-center rounded-lg bg-[#EAF4F1] text-teal-800 dark:bg-teal-400/15 dark:text-teal-300">
            <Laptop className="h-3.5 w-3.5" />
          </div>
          <div className="min-w-0 flex-1">
            <div className="truncate text-[12.5px] font-semibold text-slate-800 dark:text-slate-100">
              {settings.deviceName || t.sidebar.localDevice}
            </div>
            <div className="tabular-nums truncate text-[11px] text-slate-500 dark:text-slate-400">
              {primaryIp}
            </div>
          </div>
        </div>

        {systemStatus.platform === "windows" && <div className="mt-2.5 border-t border-teal-950/[0.06] pt-2.5 dark:border-white/[0.06]">
          {systemStatus.winfspInstalled ? (
            <div className="flex items-center gap-1.5 text-[11.5px] font-medium text-emerald-700 dark:text-emerald-400">
              <CheckCircle2 className="h-3.5 w-3.5 shrink-0" />
              <span className="truncate">{t.sidebar.winfspReady}</span>
            </div>
          ) : (
            <button
              type="button"
              onClick={onOpenWinFspModal}
              className="flex w-full items-center justify-between gap-1.5 rounded-lg bg-amber-500/12 px-2 py-1 text-[11.5px] font-medium text-amber-700 transition-colors hover:bg-amber-500/20 dark:bg-amber-400/12 dark:text-amber-300 dark:hover:bg-amber-400/20"
            >
              <span className="flex items-center gap-1.5 truncate">
                <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
                <span className="truncate">{t.sidebar.winfspMissing}</span>
              </span>
              <span className="shrink-0 text-[10.5px] underline underline-offset-2">
                {t.sidebar.installWinFsp}
              </span>
            </button>
          )}
        </div>}
      </div>
    </aside>
  );
}
