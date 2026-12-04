import {
  Radar,
  FolderUp,
  Settings,
  HardDrive,
  Laptop,
  CheckCircle2,
  AlertTriangle,
} from "lucide-react";
import { useI18n } from "../i18n";
import type { AppSettings, SystemStatus } from "../types/ipc";

export type NavTab = "discover" | "shares" | "settings";

interface SidebarProps {
  activeTab: NavTab;
  onSelectTab: (tab: NavTab) => void;
  mountedCount: number;
  activeSharesCount: number;
  settings: AppSettings;
  systemStatus: SystemStatus;
  onOpenWinFspModal: () => void;
}

export function Sidebar({
  activeTab,
  onSelectTab,
  mountedCount,
  activeSharesCount,
  settings,
  systemStatus,
  onOpenWinFspModal,
}: SidebarProps) {
  const { t } = useI18n();

  const navItems: Array<{
    id: NavTab;
    label: string;
    icon: typeof Radar;
    badge?: number;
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
    },
  ];

  const primaryIp = systemStatus.localIps[0] ?? t.sidebar.noIp;

  return (
    <aside className="flex h-full w-[216px] shrink-0 flex-col border-r border-slate-200/80 bg-white/80 px-3 py-4 backdrop-blur-sm dark:border-white/[0.07] dark:bg-[#151820]">
      {/* Brand header */}
      <div className="mb-5 flex items-center gap-2.5 px-2">
        <div className="flex h-9 w-9 items-center justify-center rounded-xl bg-gradient-to-br from-teal-500 to-emerald-600 text-white shadow-sm shadow-teal-600/25">
          <HardDrive className="h-[18px] w-[18px]" strokeWidth={2.2} />
        </div>
        <div className="min-w-0">
          <div className="text-[15px] font-semibold tracking-tight text-slate-900 dark:text-white">
            {t.app.name}
          </div>
          <div className="truncate text-[11px] text-slate-500 dark:text-slate-400">
            {t.app.tagline}
          </div>
        </div>
      </div>

      {/* Navigation */}
      <nav className="flex flex-1 flex-col gap-1" aria-label="Main navigation">
        {navItems.map((item) => {
          const Icon = item.icon;
          const active = activeTab === item.id;
          return (
            <button
              key={item.id}
              type="button"
              onClick={() => onSelectTab(item.id)}
              className={`group relative flex w-full items-center gap-2.5 rounded-xl px-3 py-2.5 text-left text-[13.5px] font-medium transition-all ${
                active
                  ? "bg-teal-500/12 text-teal-700 dark:bg-teal-400/15 dark:text-teal-300"
                  : "text-slate-600 hover:bg-slate-100/90 hover:text-slate-900 dark:text-slate-400 dark:hover:bg-white/[0.05] dark:hover:text-slate-100"
              }`}
            >
              {active && (
                <span className="absolute left-0 top-1/2 h-5 w-[3px] -translate-y-1/2 rounded-r-full bg-teal-600 dark:bg-teal-400" />
              )}
              <Icon
                className={`h-[17px] w-[17px] shrink-0 transition-colors ${
                  active
                    ? "text-teal-600 dark:text-teal-400"
                    : "text-slate-400 group-hover:text-slate-600 dark:text-slate-500 dark:group-hover:text-slate-300"
                }`}
                strokeWidth={active ? 2.2 : 1.9}
              />
              <span className="flex-1 truncate">{item.label}</span>
              {item.badge !== undefined && (
                <span
                  className={`tabular-nums rounded-full px-2 py-0.5 text-[11px] font-semibold ${
                    active
                      ? "bg-teal-600 text-white dark:bg-teal-500 dark:text-slate-950"
                      : "bg-slate-200/80 text-slate-700 dark:bg-white/10 dark:text-slate-300"
                  }`}
                >
                  {item.badge}
                </span>
              )}
            </button>
          );
        })}
      </nav>

      {/* Bottom local device identity card */}
      <div className="mt-4 rounded-2xl border border-slate-200/80 bg-[#F6F7F9] p-3 dark:border-white/[0.07] dark:bg-[#1B1F28]">
        <div className="flex items-center gap-2">
          <div className="flex h-7 w-7 shrink-0 items-center justify-center rounded-lg bg-white text-slate-600 shadow-xs dark:bg-white/[0.07] dark:text-slate-300">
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

        <div className="mt-2.5 border-t border-slate-200/70 pt-2.5 dark:border-white/[0.06]">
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
        </div>
      </div>
    </aside>
  );
}
