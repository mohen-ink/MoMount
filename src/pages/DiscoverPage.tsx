import { useMemo, useState } from "react";
import {
  RefreshCw,
  Plus,
  Search,
  FolderOpen,
  Unplug,
  RotateCw,
  Trash2,
  Monitor,
  Folder,
  ArrowUpRight,
  Wifi,
  WifiOff,
  Activity,
  KeyRound,
  Radar,
  Globe,
  HardDrive,
} from "lucide-react";
import { useI18n, formatSpeed } from "../i18n";
import {
  api,
  extractErrorMessage,
  isInvalidPasswordError,
  isWinFspMissingError,
  mountLabel,
  localizeBackendError,
} from "../services/api";
import type {
  MountState,
  MountStatusView,
  PeerView,
  RemoteShareView,
} from "../types/ipc";
import type { ToastType } from "../components/Toast";

interface DiscoverPageProps {
  peers: PeerView[];
  mounts: MountStatusView[];
  isMac: boolean;
  winfspInstalled: boolean;
  onRequestMount: (peer: PeerView, share: RemoteShareView) => void;
  onRequestReconnectWithPassword: (mount: MountStatusView) => void;
  onOpenManualPeerModal: () => void;
  onOpenWinFspModal: () => void;
  onToast: (type: ToastType, message: string) => void;
  onRefreshState: () => Promise<void>;
}

export function DiscoverPage({
  peers,
  mounts,
  isMac,
  winfspInstalled,
  onRequestMount,
  onRequestReconnectWithPassword,
  onOpenManualPeerModal,
  onOpenWinFspModal,
  onToast,
  onRefreshState,
}: DiscoverPageProps) {
  const { t, fmt, locale } = useI18n();
  const [query, setQuery] = useState("");
  const [refreshing, setRefreshing] = useState(false);
  const [busyMountIds, setBusyMountIds] = useState<Record<string, boolean>>({});
  const [busyPeerIds, setBusyPeerIds] = useState<Record<string, boolean>>({});

  const mountedByShareKey = useMemo(() => {
    const map = new Map<string, MountStatusView>();
    for (const m of mounts) {
      map.set(`${m.deviceId}::${m.shareId}`, m);
    }
    return map;
  }, [mounts]);

  const filteredPeers = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return peers;
    return peers.filter((peer) => {
      if (peer.deviceName.toLowerCase().includes(q)) return true;
      if (peer.ip.toLowerCase().includes(q)) return true;
      return peer.shares.some((s) => s.name.toLowerCase().includes(q));
    });
  }, [peers, query]);

  const setMountBusy = (id: string, busy: boolean) => {
    setBusyMountIds((prev) => ({ ...prev, [id]: busy }));
  };

  const handleRefresh = async () => {
    if (refreshing) return;
    setRefreshing(true);
    try {
      await api.refreshDiscovery();
      await onRefreshState();
      onToast("info", t.discover.toast.refreshed);
    } catch (err) {
      onToast("error", extractErrorMessage(err));
    } finally {
      setTimeout(() => setRefreshing(false), 450);
    }
  };

  const handleOpenExplorer = async (driveLetter: string) => {
    try {
      await api.openDriveInExplorer(driveLetter);
    } catch (err) {
      onToast("error", `${t.discover.toast.explorerFailed}: ${extractErrorMessage(err)}`);
    }
  };

  const handleUnmount = async (mount: MountStatusView) => {
    setMountBusy(mount.mountId, true);
    try {
      await api.unmountShare(mount.mountId);
      await onRefreshState();
      onToast(
        "success",
        fmt(t.discover.toast.unmounted, {
          drive: mountLabel(mount, isMac),
        })
      );
    } catch (err) {
      onToast("error", extractErrorMessage(err));
    } finally {
      setMountBusy(mount.mountId, false);
    }
  };

  const handleReconnect = async (mount: MountStatusView) => {
    if (!winfspInstalled) {
      onOpenWinFspModal();
      return;
    }
    if (mount.state === "authFailed" || !mount.hasSavedPassword) {
      onRequestReconnectWithPassword(mount);
      return;
    }
    setMountBusy(mount.mountId, true);
    try {
      const connected = await api.reconnectMount(mount.mountId);
      await onRefreshState();
      onToast(
        "success",
        fmt(t.discover.toast.reconnected, {
          drive: mountLabel(connected, isMac),
        })
      );
    } catch (err) {
      if (!isMac && isWinFspMissingError(err)) {
        onOpenWinFspModal();
      } else if (isInvalidPasswordError(err)) {
        onRequestReconnectWithPassword(mount);
      } else {
        onToast("error", localizeBackendError(err, locale));
      }
    } finally {
      setMountBusy(mount.mountId, false);
    }
  };

  const handleRemoveMount = async (mount: MountStatusView) => {
    setMountBusy(mount.mountId, true);
    try {
      await api.removeSavedMount(mount.mountId);
      await onRefreshState();
      onToast("info", t.discover.toast.mountRemoved);
    } catch (err) {
      onToast("error", extractErrorMessage(err));
    } finally {
      setMountBusy(mount.mountId, false);
    }
  };

  const handleRemovePeer = async (peer: PeerView) => {
    setBusyPeerIds((prev) => ({ ...prev, [peer.deviceId]: true }));
    try {
      await api.removeManualPeer(peer.deviceId);
      await onRefreshState();
      onToast("info", t.discover.toast.peerRemoved);
    } catch (err) {
      onToast("error", extractErrorMessage(err));
    } finally {
      setBusyPeerIds((prev) => ({ ...prev, [peer.deviceId]: false }));
    }
  };

  const renderStateBadge = (mount: MountStatusView) => {
    const speed = formatSpeed(mount.speedBytesPerSec);
    const state: MountState = mount.state;

    if (state === "mounted") {
      return (
        <span className="inline-flex items-center gap-1.5 rounded-full bg-emerald-500/12 px-2.5 py-0.5 text-[11.5px] font-medium text-emerald-700 dark:bg-emerald-400/15 dark:text-emerald-300">
          <span className="h-1.5 w-1.5 rounded-full bg-emerald-500 dark:bg-emerald-400" />
          <span>{t.discover.state.mounted}</span>
          {speed && (
            <span className="tabular-nums ml-0.5 inline-flex items-center gap-0.5 border-l border-emerald-600/20 pl-1.5 text-[11px] font-semibold">
              <Activity className="h-3 w-3" />
              {speed}
            </span>
          )}
        </span>
      );
    }

    if (state === "reconnecting" || state === "connecting" || state === "unmountingOffline") {
      const label =
        state === "reconnecting"
          ? t.discover.state.reconnecting
          : state === "connecting"
            ? t.discover.state.connecting
            : t.discover.state.unmountingOffline;
      return (
        <span className="inline-flex items-center gap-1.5 rounded-full bg-amber-500/14 px-2.5 py-0.5 text-[11.5px] font-medium text-amber-700 dark:bg-amber-400/15 dark:text-amber-300">
          <span className="h-1.5 w-1.5 animate-pulse rounded-full bg-amber-500 dark:bg-amber-400" />
          <span>{label}</span>
        </span>
      );
    }

    if (state === "authFailed") {
      return (
        <span className="inline-flex items-center gap-1.5 rounded-full bg-rose-500/14 px-2.5 py-0.5 text-[11.5px] font-medium text-rose-700 dark:bg-rose-400/15 dark:text-rose-300">
          <KeyRound className="h-3 w-3" />
          <span>{t.discover.state.authFailed}</span>
        </span>
      );
    }

    return (
      <span className="inline-flex items-center gap-1.5 rounded-full bg-slate-200/80 px-2.5 py-0.5 text-[11.5px] font-medium text-slate-600 dark:bg-white/10 dark:text-slate-400">
        <span className="h-1.5 w-1.5 rounded-full bg-slate-400" />
        <span>{t.discover.state.disconnected}</span>
      </span>
    );
  };

  return (
    <div className="space-y-6">
      {/* Header & Top Action Bar */}
      <div className="flex flex-col gap-4 sm:flex-row sm:items-end sm:justify-between">
        <div>
          <h1 className="text-xl font-semibold tracking-tight text-slate-900 dark:text-white">
            {t.discover.title}
          </h1>
          <p className="mt-1 flex items-center gap-2 text-xs text-slate-500 dark:text-slate-400">
            <span className="relative flex h-2 w-2">
              <span className="absolute inline-flex h-full w-full animate-ping rounded-full bg-teal-400 opacity-60" />
              <span className="relative inline-flex h-2 w-2 rounded-full bg-teal-500" />
            </span>
            {t.discover.scanning}
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <div className="relative min-w-[200px] flex-1 sm:w-56 sm:flex-none">
            <Search className="pointer-events-none absolute top-1/2 left-3 h-3.5 w-3.5 -translate-y-1/2 text-slate-400" />
            <input
              type="text"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder={t.discover.searchPlaceholder}
              className="w-full rounded-xl border border-slate-200/90 bg-white py-2 pr-3 pl-8.5 text-xs text-slate-800 placeholder:text-slate-400 focus:border-teal-500 focus:ring-2 focus:ring-teal-500/20 focus:outline-none dark:border-white/[0.09] dark:bg-[#191C23] dark:text-slate-100 dark:placeholder:text-slate-500"
            />
          </div>

          <button
            type="button"
            onClick={handleRefresh}
            disabled={refreshing}
            className="inline-flex items-center gap-1.5 rounded-xl border border-slate-200/90 bg-white px-3 py-2 text-xs font-medium text-slate-700 shadow-2xs transition-colors hover:bg-slate-50 disabled:opacity-60 dark:border-white/[0.09] dark:bg-[#191C23] dark:text-slate-200 dark:hover:bg-white/[0.06]"
          >
            <RefreshCw className={`h-3.5 w-3.5 ${refreshing ? "animate-spin" : ""}`} />
            {t.discover.refreshBtn}
          </button>

          <button
            type="button"
            onClick={onOpenManualPeerModal}
            className="inline-flex items-center gap-1.5 rounded-xl bg-teal-600 px-3.5 py-2 text-xs font-semibold text-white shadow-xs transition-colors hover:bg-teal-700 dark:bg-teal-500 dark:text-slate-950 dark:hover:bg-teal-400"
          >
            <Plus className="h-3.5 w-3.5" strokeWidth={2.5} />
            {t.discover.addManualIp}
          </button>
        </div>
      </div>

      {/* Section 1: Mounted & Auto-Reconnect */}
      {mounts.length > 0 && (
        <section className="space-y-3">
          <div className="flex items-center justify-between">
            <h2 className="text-xs font-semibold tracking-wider text-slate-500 uppercase dark:text-slate-400">
              {t.discover.mountedSection}
            </h2>
            <span className="tabular-nums text-[11px] font-medium text-slate-400 dark:text-slate-500">
              {mounts.length}
            </span>
          </div>

          <div className="grid gap-3">
            {mounts.map((mount) => {
              const drive = isMac ? mount.mountPath ?? "" : mount.driveLetter.replace(":", "").toUpperCase();
              const busy = Boolean(busyMountIds[mount.mountId]);
              const isMounted = mount.state === "mounted";
              const isAuthFailed = mount.state === "authFailed";
              const isDisconnected = mount.state === "disconnected";
              const isReconnecting = mount.state === "reconnecting";

              return (
                <div
                  key={mount.mountId}
                  className="group flex flex-col gap-3 rounded-2xl border border-slate-200/85 bg-white p-4 shadow-2xs transition-all hover:border-slate-300/90 sm:flex-row sm:items-center sm:justify-between dark:border-white/[0.08] dark:bg-[#191C23] dark:hover:border-white/[0.14]"
                >
                  <div className="flex min-w-0 items-center gap-3.5">
                    {/* Prominent Drive Letter Badge */}
                    <div
                      className={`tabular-nums flex h-12 w-12 shrink-0 items-center justify-center rounded-xl text-base font-bold tracking-tight transition-colors ${
                        isMounted
                          ? "bg-teal-600 text-white shadow-sm shadow-teal-600/20 dark:bg-teal-500 dark:text-slate-950"
                          : isReconnecting
                            ? "bg-amber-500/15 text-amber-700 dark:bg-amber-400/15 dark:text-amber-300"
                            : isAuthFailed
                              ? "bg-rose-500/15 text-rose-700 dark:bg-rose-400/15 dark:text-rose-300"
                              : "bg-slate-100 text-slate-500 dark:bg-white/[0.07] dark:text-slate-400"
                      }`}
                    >
                      {isMac ? <Folder className="h-6 w-6" /> : drive + ":"}
                    </div>

                    <div className="min-w-0 flex-1">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="truncate text-[14.5px] font-semibold text-slate-900 dark:text-white">
                          {mount.shareName}
                        </span>
                        {renderStateBadge(mount)}
                        <span className="rounded-md bg-slate-100 px-1.5 py-0.5 text-[10.5px] font-medium text-slate-600 dark:bg-white/[0.07] dark:text-slate-300">
                          {mount.readOnly ? t.common.readOnly : t.common.readWrite}
                        </span>
                      </div>

                      <div className="mt-1 flex flex-wrap items-center gap-x-2.5 gap-y-0.5 text-xs text-slate-500 dark:text-slate-400">
                        <span className="truncate">{mount.deviceName}</span>
                        <span className="opacity-40">·</span>
                        <span className="tabular-nums">{mount.ip}</span>
                        {mount.autoMount && (
                          <>
                            <span className="opacity-40">·</span>
                            <span className="text-teal-700 dark:text-teal-400">
                              {t.discover.autoReconnectTag}
                            </span>
                          </>
                        )}
                      </div>

                      {isMac && drive && (
                        <div title={drive} className="mt-1 truncate text-xs text-slate-500 dark:text-slate-400">
                          {drive}
                        </div>
                      )}
                      {mount.error && (
                        <div className="mt-1 truncate text-[11.5px] text-rose-600 dark:text-rose-400">
                          {localizeBackendError(mount.error, locale)}
                        </div>
                      )}
                    </div>
                  </div>

                  {/* Quick action buttons */}
                  <div className="flex shrink-0 flex-wrap items-center gap-2 sm:justify-end">
                    {isMounted && (
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => handleOpenExplorer(drive)}
                        className="inline-flex items-center gap-1.5 rounded-xl bg-teal-600 px-3 py-1.5 text-xs font-semibold text-white transition-colors hover:bg-teal-700 disabled:opacity-50 dark:bg-teal-500 dark:text-slate-950 dark:hover:bg-teal-400"
                      >
                        <FolderOpen className="h-3.5 w-3.5" />
                        {isMac ? t.discover.openFinder : t.discover.openDrive}
                      </button>
                    )}

                    {(isMounted || mount.state === "connecting" || isReconnecting) && (
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => handleUnmount(mount)}
                        className="inline-flex items-center gap-1.5 rounded-xl border border-slate-200 bg-white px-3 py-1.5 text-xs font-medium text-slate-700 transition-colors hover:bg-slate-50 disabled:opacity-50 dark:border-white/10 dark:bg-white/[0.04] dark:text-slate-200 dark:hover:bg-white/[0.08]"
                      >
                        <Unplug className="h-3.5 w-3.5" />
                        {t.discover.unmount}
                      </button>
                    )}

                    {(isDisconnected || isAuthFailed) && (
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => handleReconnect(mount)}
                        className={`inline-flex items-center gap-1.5 rounded-xl px-3 py-1.5 text-xs font-semibold transition-colors disabled:opacity-50 ${
                          isAuthFailed
                            ? "bg-rose-600 text-white hover:bg-rose-700 dark:bg-rose-500 dark:hover:bg-rose-400"
                            : "bg-teal-600 text-white hover:bg-teal-700 dark:bg-teal-500 dark:text-slate-950 dark:hover:bg-teal-400"
                        }`}
                      >
                        {isAuthFailed ? (
                          <KeyRound className="h-3.5 w-3.5" />
                        ) : (
                          <RotateCw className={`h-3.5 w-3.5 ${busy ? "animate-spin" : ""}`} />
                        )}
                        {isAuthFailed
                          ? t.discover.reenterPassword
                          : t.discover.reconnect}
                      </button>
                    )}

                    <button
                      type="button"
                      disabled={busy}
                      onClick={() => handleRemoveMount(mount)}
                      title={t.discover.removeMount}
                      className="rounded-xl p-1.5 text-slate-400 transition-colors hover:bg-rose-50 hover:text-rose-600 disabled:opacity-50 dark:hover:bg-rose-500/10 dark:hover:text-rose-400"
                    >
                      <Trash2 className="h-4 w-4" />
                    </button>
                  </div>
                </div>
              );
            })}
          </div>
        </section>
      )}

      {/* Section 2: Discovered LAN Peers & Shares */}
      <section className="space-y-3">
        <div className="flex items-center justify-between">
          <h2 className="text-xs font-semibold tracking-wider text-slate-500 uppercase dark:text-slate-400">
            {t.discover.lanSection}
          </h2>
          {filteredPeers.length > 0 && (
            <span className="tabular-nums text-[11px] font-medium text-slate-400 dark:text-slate-500">
              {fmt(t.discover.deviceCount, { count: filteredPeers.length })}
            </span>
          )}
        </div>

        {filteredPeers.length === 0 ? (
          <div className="flex flex-col items-center justify-center rounded-2xl border border-dashed border-slate-300/90 bg-white/70 px-6 py-12 text-center dark:border-white/10 dark:bg-[#191C23]/60">
            <div className="flex h-12 w-12 items-center justify-center rounded-2xl bg-teal-500/10 text-teal-600 dark:bg-teal-400/12 dark:text-teal-400">
              <Radar className="h-6 w-6" />
            </div>
            <h3 className="mt-4 text-sm font-semibold text-slate-800 dark:text-slate-100">
              {t.discover.emptyTitle}
            </h3>
            <p className="mt-1.5 max-w-md text-xs leading-relaxed text-slate-500 dark:text-slate-400">
              {t.discover.emptyDesc}
            </p>
            <div className="mt-5 flex items-center gap-2.5">
              <button
                type="button"
                onClick={handleRefresh}
                className="inline-flex items-center gap-1.5 rounded-xl border border-slate-200 bg-white px-3.5 py-2 text-xs font-medium text-slate-700 transition-colors hover:bg-slate-50 dark:border-white/10 dark:bg-white/[0.04] dark:text-slate-200 dark:hover:bg-white/[0.08]"
              >
                <RefreshCw className={`h-3.5 w-3.5 ${refreshing ? "animate-spin" : ""}`} />
                {t.discover.refreshBtn}
              </button>
              <button
                type="button"
                onClick={onOpenManualPeerModal}
                className="inline-flex items-center gap-1.5 rounded-xl bg-teal-600 px-3.5 py-2 text-xs font-semibold text-white transition-colors hover:bg-teal-700 dark:bg-teal-500 dark:text-slate-950 dark:hover:bg-teal-400"
              >
                <Plus className="h-3.5 w-3.5" />
                {t.discover.addManualIp}
              </button>
            </div>
          </div>
        ) : (
          <div className="grid gap-3.5">
            {filteredPeers.map((peer) => {
              const removing = Boolean(busyPeerIds[peer.deviceId]);
              return (
                <div
                  key={peer.deviceId}
                  className="overflow-hidden rounded-2xl border border-slate-200/85 bg-white shadow-2xs dark:border-white/[0.08] dark:bg-[#191C23]"
                >
                  {/* Device header */}
                  <div className="flex items-center justify-between gap-3 border-b border-slate-100 px-4 py-3 dark:border-white/[0.06]">
                    <div className="flex min-w-0 items-center gap-3">
                      <div className="relative flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-slate-100 text-slate-600 dark:bg-white/[0.06] dark:text-slate-300">
                        <Monitor className="h-4.5 w-4.5" />
                        <span
                          className={`absolute -right-0.5 -bottom-0.5 h-2.5 w-2.5 rounded-full ring-2 ring-white dark:ring-[#191C23] ${
                            peer.online ? "bg-emerald-500" : "bg-slate-400"
                          }`}
                        />
                      </div>

                      <div className="min-w-0">
                        <div className="flex items-center gap-2">
                          <span className="truncate text-sm font-semibold text-slate-900 dark:text-white">
                            {peer.deviceName}
                          </span>
                          {peer.isManual && (
                            <span className="inline-flex items-center gap-1 rounded-md bg-sky-500/12 px-1.5 py-0.5 text-[10.5px] font-medium text-sky-700 dark:bg-sky-400/15 dark:text-sky-300">
                              <Globe className="h-2.5 w-2.5" />
                              {t.common.manual}
                            </span>
                          )}
                        </div>
                        <div className="mt-0.5 flex items-center gap-2 text-[11.5px] text-slate-500 dark:text-slate-400">
                          <span className="tabular-nums">
                            {peer.ip}:{peer.controlPort}
                          </span>
                          <span className="opacity-40">·</span>
                          <span className="inline-flex items-center gap-1">
                            {peer.online ? (
                              <>
                                <Wifi className="h-3 w-3 text-emerald-500" />
                                {t.common.online}
                              </>
                            ) : (
                              <>
                                <WifiOff className="h-3 w-3 text-slate-400" />
                                {t.common.offline}
                              </>
                            )}
                          </span>
                        </div>
                      </div>
                    </div>

                    <div className="flex items-center gap-2">
                      <span className="tabular-nums text-[11px] text-slate-400 dark:text-slate-500">
                        {fmt(t.discover.shareCount, { count: peer.shares.length })}
                      </span>
                      {peer.isManual && (
                        <button
                          type="button"
                          disabled={removing}
                          onClick={() => handleRemovePeer(peer)}
                          title={t.discover.removePeer}
                          className="rounded-lg p-1.5 text-slate-400 transition-colors hover:bg-rose-50 hover:text-rose-600 disabled:opacity-50 dark:hover:bg-rose-500/10 dark:hover:text-rose-400"
                        >
                          <Trash2 className="h-3.5 w-3.5" />
                        </button>
                      )}
                    </div>
                  </div>

                  {/* Share rows */}
                  {peer.shares.length === 0 ? (
                    <div className="px-4 py-3.5 text-xs text-slate-400 dark:text-slate-500">
                      {t.discover.noSharesOnDevice}
                    </div>
                  ) : (
                    <div className="divide-y divide-slate-100 dark:divide-white/[0.05]">
                      {peer.shares.map((share) => {
                        const existingMount = mountedByShareKey.get(
                          `${peer.deviceId}::${share.shareId}`
                        );
                        const isCurrentlyMounted =
                          existingMount?.state === "mounted";
                        const driveLetter = isMac ? existingMount?.mountPath : existingMount?.driveLetter
                          .replace(":", "")
                          .toUpperCase();

                        return (
                          <div
                            key={share.shareId}
                            className="flex items-center justify-between gap-3 px-4 py-3 transition-colors hover:bg-slate-50/80 dark:hover:bg-white/[0.025]"
                          >
                            <div className="flex min-w-0 items-center gap-3">
                              <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-teal-500/10 text-teal-600 dark:bg-teal-400/12 dark:text-teal-400">
                                <Folder className="h-4 w-4" />
                              </div>
                              <div className="min-w-0">
                                <div className="flex items-center gap-2">
                                  <span className="truncate text-[13.5px] font-medium text-slate-800 dark:text-slate-100">
                                    {share.name}
                                  </span>
                                  <span
                                    className={`shrink-0 rounded-md px-1.5 py-0.5 text-[10.5px] font-medium ${
                                      share.readOnly
                                        ? "bg-slate-100 text-slate-600 dark:bg-white/[0.08] dark:text-slate-300"
                                        : "bg-teal-500/12 text-teal-700 dark:bg-teal-400/15 dark:text-teal-300"
                                    }`}
                                  >
                                    {share.readOnly
                                      ? t.common.readOnly
                                      : t.common.readWrite}
                                  </span>
                                </div>
                              </div>
                            </div>

                            {isCurrentlyMounted && driveLetter ? (
                              <button
                                type="button"
                                onClick={() => handleOpenExplorer(driveLetter)}
                                className="tabular-nums inline-flex shrink-0 items-center gap-1.5 rounded-xl border border-emerald-500/30 bg-emerald-500/10 px-3 py-1.5 text-xs font-semibold text-emerald-700 transition-colors hover:bg-emerald-500/18 dark:border-emerald-400/25 dark:bg-emerald-400/12 dark:text-emerald-300 dark:hover:bg-emerald-400/20"
                              >
                                <HardDrive className="h-3.5 w-3.5" />
                                {isMac ? t.discover.openFinder : fmt(t.discover.mountedAt, { drive: driveLetter })}
                                <ArrowUpRight className="h-3.5 w-3.5" />
                              </button>
                            ) : (
                              <button
                                type="button"
                                disabled={!peer.online || !share.online}
                                onClick={() => onRequestMount(peer, share)}
                                className="inline-flex shrink-0 items-center gap-1.5 rounded-xl bg-slate-900 px-3.5 py-1.5 text-xs font-semibold text-white transition-colors hover:bg-teal-600 disabled:cursor-not-allowed disabled:opacity-45 dark:bg-white/12 dark:text-white dark:hover:bg-teal-500 dark:hover:text-slate-950"
                              >
                                <HardDrive className="h-3.5 w-3.5" />
                                {t.discover.mount}
                              </button>
                            )}
                          </div>
                        );
                      })}
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        )}
      </section>
    </div>
  );
}
