import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AlertTriangle, Download, X, Loader2 } from "lucide-react";
import { I18nProvider, useI18n } from "./i18n";
import { api, extractErrorMessage, initialPlatform, mountLabel } from "./services/api";
import type {
  AppStateSnapshot,
  LocalShareView,
  MountStatusView,
  PeerView,
  RemoteShareView,
  ThemeMode,
  UpdateCheckResult,
} from "./types/ipc";
import { Sidebar, type NavTab } from "./components/Sidebar";
import { TitleBar } from "./components/TitleBar";
import { ToastContainer, type ToastItem, type ToastType } from "./components/Toast";
import { WinFspModal } from "./components/WinFspModal";
import { UpdateModal } from "./components/UpdateModal";
import { MountModal, type MountModalTarget } from "./components/MountModal";
import { ShareModal, type ShareModalInitial } from "./components/ShareModal";
import { ManualPeerModal } from "./components/ManualPeerModal";
import { DiscoverPage } from "./pages/DiscoverPage";
import { SharesPage } from "./pages/SharesPage";
import { SettingsPage } from "./pages/SettingsPage";

const INITIAL_FALLBACK_STATE: AppStateSnapshot = {
  settings: {
    deviceId: "",
    deviceName: "MoMount",
    controlPort: 45821,
    autostart: false,
    minimizeToTray: true,
    autoCheckUpdates: true,
    theme: "system",
    language: "zh-CN",
  },
  systemStatus: {
    ...initialPlatform,
    appVersion: "0.1.0",
    winfspInstalled: true,
    winfspVersion: null,
    rcloneAvailable: true,
    rcloneVersion: null,
    vfsCacheBytes: 0,
    localIps: [],
    controlPort: 45821,
    firewallRuleHint: "",
  },
  localShares: [],
  peers: [],
  mounts: [],
};

function useThemeSync(theme: ThemeMode) {
  useEffect(() => {
    const root = document.documentElement;
    const media = window.matchMedia("(prefers-color-scheme: dark)");

    const apply = () => {
      const isDark =
        theme === "dark" || (theme === "system" && media.matches);
      root.classList.toggle("dark", isDark);
      api.syncWindowTheme(isDark).catch(() => {});
    };

    apply();
    media.addEventListener("change", apply);
    return () => media.removeEventListener("change", apply);
  }, [theme]);
}

function AppShell({
  state,
  loading,
  onRefreshState,
}: {
  state: AppStateSnapshot;
  loading: boolean;
  onRefreshState: () => Promise<void>;
}) {
  const { t, fmt } = useI18n();
  const isMac = state.systemStatus.platform === "macos";
  const needsWinFsp = !isMac && !state.systemStatus.winfspInstalled;
  const [activeTab, setActiveTab] = useState<NavTab>("discover");
  const [bannerDismissed, setBannerDismissed] = useState(false);

  // Modals state
  const [winfspOpen, setWinfspOpen] = useState(false);
  const [manualPeerOpen, setManualPeerOpen] = useState(false);
  const [mountTarget, setMountTarget] = useState<MountModalTarget | null>(null);
  const [shareModal, setShareModal] = useState<ShareModalInitial | null>(null);

  // Auto-update state
  const [availableUpdate, setAvailableUpdate] =
    useState<UpdateCheckResult | null>(null);
  const [updateModalOpen, setUpdateModalOpen] = useState(false);
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const autoCheckTriggeredRef = useRef(false);

  // Toasts
  const [toasts, setToasts] = useState<ToastItem[]>([]);

  const pushToast = useCallback((type: ToastType, message: string) => {
    const id = `${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
    setToasts((prev) => [...prev.slice(-3), { id, type, message }]);
    setTimeout(() => {
      setToasts((prev) => prev.filter((item) => item.id !== id));
    }, 3600);
  }, []);

  const dismissToast = useCallback((id: string) => {
    setToasts((prev) => prev.filter((item) => item.id !== id));
  }, []);

  const handleCheckForUpdates = useCallback(
    async (silent = false) => {
      setCheckingUpdate(true);
      try {
        const res = await api.checkForUpdates();
        if (res.hasUpdate) {
          setAvailableUpdate(res);
          setUpdateModalOpen(true);
        } else {
          setAvailableUpdate(null);
          if (!silent) {
            pushToast(
              "info",
              fmt(t.settings.updates.upToDate, { version: res.currentVersion })
            );
          }
        }
      } catch (err) {
        if (!silent) {
          pushToast("error", extractErrorMessage(err));
        }
      } finally {
        setCheckingUpdate(false);
      }
    },
    [fmt, pushToast, t.settings.updates.upToDate]
  );

  // Silent background check shortly after startup when enabled
  useEffect(() => {
    if (
      loading ||
      !state.settings.autoCheckUpdates ||
      autoCheckTriggeredRef.current
    ) {
      return;
    }
    autoCheckTriggeredRef.current = true;
    const timer = window.setTimeout(() => {
      handleCheckForUpdates(true).catch(() => {});
    }, 2500);
    return () => window.clearTimeout(timer);
  }, [loading, state.settings.autoCheckUpdates, handleCheckForUpdates]);

  const mountedCount = useMemo(
    () => state.mounts.filter((m) => m.state === "mounted").length,
    [state.mounts]
  );

  const activeSharesCount = useMemo(
    () => state.localShares.filter((s) => s.running).length,
    [state.localShares]
  );

  const handleRequestMount = useCallback(
    (peer: PeerView, share: RemoteShareView) => {
      if (needsWinFsp) {
        setWinfspOpen(true);
        return;
      }
      setMountTarget({ mode: "mount", peer, share });
    },
    [needsWinFsp]
  );

  const handleRequestReconnectWithPassword = useCallback(
    (mount: MountStatusView) => {
      if (needsWinFsp) {
        setWinfspOpen(true);
        return;
      }
      setMountTarget({ mode: "reconnect", mount });
    },
    [needsWinFsp]
  );

  const handleOpenCreateShare = useCallback(
    (prefillPath?: string, prefillName?: string) => {
      setShareModal({
        mode: "create",
        prefillPath,
        prefillName,
      });
    },
    []
  );

  const handleOpenEditShare = useCallback((share: LocalShareView) => {
    setShareModal({ mode: "edit", share });
  }, []);

  const handleCloseMountModal = useCallback(() => setMountTarget(null), []);
  const handleCloseShareModal = useCallback(() => setShareModal(null), []);
  const handleCloseManualPeerModal = useCallback(() => setManualPeerOpen(false), []);
  const handleCloseWinFspModal = useCallback(() => setWinfspOpen(false), []);
  const handleOpenWinFspModal = useCallback(() => setWinfspOpen(true), []);
  const handleCloseUpdateModal = useCallback(() => setUpdateModalOpen(false), []);
  const handleOpenUpdateModal = useCallback(() => setUpdateModalOpen(true), []);

  const showWinFspBanner =
    !loading && needsWinFsp && !bannerDismissed;

  return (
    <div className="flex h-full w-full overflow-hidden bg-[#F6F7F9] text-slate-900 dark:bg-[#111318] dark:text-slate-100">
      <Sidebar
        activeTab={activeTab}
        onSelectTab={setActiveTab}
        mountedCount={mountedCount}
        activeSharesCount={activeSharesCount}
        settings={state.settings}
        systemStatus={state.systemStatus}
        availableUpdate={availableUpdate}
        onOpenWinFspModal={handleOpenWinFspModal}
        onOpenUpdateModal={handleOpenUpdateModal}
      />

      <main className="flex min-w-0 flex-1 flex-col overflow-hidden">
        <TitleBar isMac={isMac} />

        {/* Optional dismissible WinFsp missing banner */}
        {showWinFspBanner && (
          <div className="shrink-0 border-b border-amber-500/20 bg-amber-500/[0.09] px-6 py-2.5 dark:bg-amber-400/[0.08]">
            <div className="mx-auto flex max-w-4xl flex-wrap items-center justify-between gap-3">
              <div className="flex min-w-0 items-center gap-2.5">
                <AlertTriangle className="h-4 w-4 shrink-0 text-amber-600 dark:text-amber-400" />
                <div className="min-w-0 text-xs">
                  <span className="font-semibold text-amber-900 dark:text-amber-200">
                    {t.banner.winfspTitle}
                  </span>
                  <span className="ml-2 text-amber-800/80 dark:text-amber-300/80">
                    {t.banner.winfspDesc}
                  </span>
                </div>
              </div>
              <div className="flex shrink-0 items-center gap-2">
                <button
                  type="button"
                  onClick={() => setWinfspOpen(true)}
                  className="inline-flex items-center gap-1.5 rounded-lg bg-amber-600 px-3 py-1 text-xs font-semibold text-white transition-colors hover:bg-amber-700 dark:bg-amber-400 dark:text-slate-950 dark:hover:bg-amber-300"
                >
                  <Download className="h-3.5 w-3.5" />
                  {t.banner.installNow}
                </button>
                <button
                  type="button"
                  onClick={() => setBannerDismissed(true)}
                  title={t.banner.dismiss}
                  className="rounded-lg p-1 text-amber-700/70 transition-colors hover:bg-amber-500/15 hover:text-amber-900 dark:text-amber-300/70 dark:hover:text-amber-100"
                >
                  <X className="h-3.5 w-3.5" />
                </button>
              </div>
            </div>
          </div>
        )}

        {/* Main scrollable viewport */}
        <div className="flex-1 overflow-y-auto px-6 pt-2 pb-6 sm:px-8">
          <div className="mx-auto max-w-4xl">
            {loading ? (
              <div className="flex h-64 items-center justify-center gap-2.5 text-sm text-slate-400">
                <Loader2 className="h-4 w-4 animate-spin text-teal-600 dark:text-teal-400" />
                {t.common.loading}
              </div>
            ) : activeTab === "discover" ? (
              <DiscoverPage
                peers={state.peers}
                mounts={state.mounts}
                isMac={isMac}
                winfspInstalled={!needsWinFsp}
                onRequestMount={handleRequestMount}
                onRequestReconnectWithPassword={
                  handleRequestReconnectWithPassword
                }
                onOpenManualPeerModal={() => setManualPeerOpen(true)}
                onOpenWinFspModal={() => setWinfspOpen(true)}
                onToast={pushToast}
                onRefreshState={onRefreshState}
              />
            ) : activeTab === "shares" ? (
              <SharesPage
                isMac={isMac}
                shares={state.localShares}
                onOpenCreateShare={handleOpenCreateShare}
                onOpenEditShare={handleOpenEditShare}
                onToast={pushToast}
                onRefreshState={onRefreshState}
              />
            ) : (
              <SettingsPage
                settings={state.settings}
                systemStatus={state.systemStatus}
                availableUpdate={availableUpdate}
                checkingUpdate={checkingUpdate}
                onCheckForUpdates={handleCheckForUpdates}
                onOpenUpdateModal={handleOpenUpdateModal}
                onOpenWinFspModal={handleOpenWinFspModal}
                onToast={pushToast}
                onRefreshState={onRefreshState}
              />
            )}
          </div>
        </div>
      </main>

      {/* Modals */}
      <MountModal
        isMac={isMac}
        mountsRoot={state.systemStatus.defaultMountsRoot}
        target={mountTarget}
        onClose={handleCloseMountModal}
        onRequireWinFsp={handleOpenWinFspModal}
        onSuccess={async (mounted) => {
          const wasReconnect = mountTarget?.mode === "reconnect";
          setMountTarget(null);
          await onRefreshState();
          pushToast(
            "success",
            fmt(
              wasReconnect
                ? t.discover.toast.reconnected
                : t.discover.toast.mounted,
              { drive: mountLabel(mounted, isMac) }
            )
          );
        }}
      />

      <ShareModal
        isMac={isMac}
        initial={shareModal}
        onClose={handleCloseShareModal}
        onSaved={async (share, isEdit) => {
          setShareModal(null);
          await onRefreshState();
          pushToast(
            "success",
            fmt(isEdit ? t.shares.toast.updated : t.shares.toast.created, {
              name: share.name,
            })
          );
        }}
      />

      <ManualPeerModal
        open={manualPeerOpen}
        onClose={handleCloseManualPeerModal}
        onAdded={async (peer) => {
          setManualPeerOpen(false);
          await onRefreshState();
          pushToast(
            "success",
            fmt(t.modals.manualPeer.successAdded, { name: peer.deviceName })
          );
        }}
      />

      {!isMac && <WinFspModal
        open={winfspOpen}
        systemStatus={state.systemStatus}
        onClose={handleCloseWinFspModal}
        onInstalled={onRefreshState}
      />}

      <UpdateModal
        open={updateModalOpen}
        update={availableUpdate}
        onClose={handleCloseUpdateModal}
      />

      <ToastContainer toasts={toasts} onDismiss={dismissToast} />
    </div>
  );
}

export default function App() {
  const [state, setState] = useState<AppStateSnapshot>(INITIAL_FALLBACK_STATE);
  const [loading, setLoading] = useState(true);

  useThemeSync(state.settings.theme);

  const refreshState = useCallback(async () => {
    try {
      const snapshot = await api.getAppState();
      setState(snapshot);
    } catch (err) {
      console.error("Failed to fetch app state:", extractErrorMessage(err));
    }
  }, []);

  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | null = null;

    api
      .getAppState()
      .then((snapshot) => {
        if (active) setState(snapshot);
      })
      .catch((err) => {
        console.error("Initial getAppState failed:", extractErrorMessage(err));
      })
      .finally(() => {
        if (active) setLoading(false);
      });

    api
      .onStateChanged((snapshot) => {
        if (active) setState(snapshot);
      })
      .then((fn) => {
        if (active) {
          unlisten = fn;
        } else {
          fn();
        }
      });

    return () => {
      active = false;
      unlisten?.();
    };
  }, []);

  return (
    <I18nProvider language={state.settings.language}>
      <AppShell state={state} loading={loading} onRefreshState={refreshState} />
    </I18nProvider>
  );
}
