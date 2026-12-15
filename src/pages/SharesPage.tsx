import { useEffect, useState } from "react";
import {
  FolderPlus,
  HardDrive,
  Folder,
  Pencil,
  Trash2,
  Upload,
  AlertCircle,
  Check,
} from "lucide-react";
import { useI18n, formatBytes } from "../i18n";
import { api, extractErrorMessage } from "../services/api";
import type { LocalDriveInfo, LocalShareView } from "../types/ipc";
import type { ToastType } from "../components/Toast";

interface SharesPageProps {
  isMac: boolean;
  shares: LocalShareView[];
  onOpenCreateShare: (prefillPath?: string, prefillName?: string) => void;
  onOpenEditShare: (share: LocalShareView) => void;
  onToast: (type: ToastType, message: string) => void;
  onRefreshState: () => Promise<void>;
}

function normalizePathKey(p: string): string {
  return p.replace(/[\\/]+$/, "").toLowerCase();
}

export function SharesPage({
  isMac,
  shares,
  onOpenCreateShare,
  onOpenEditShare,
  onToast,
  onRefreshState,
}: SharesPageProps) {
  const { t, fmt } = useI18n();
  const [drives, setDrives] = useState<LocalDriveInfo[]>([]);
  const [isDragging, setIsDragging] = useState(false);
  const [busyIds, setBusyIds] = useState<Record<string, boolean>>({});
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);

  useEffect(() => {
    if (isMac) return;
    api
      .listLocalDrives()
      .then(setDrives)
      .catch(() => setDrives([]));
  }, [isMac]);

  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | null = null;
    api
      .onDragDrop({
        onEnter: () => setIsDragging(true),
        onLeave: () => setIsDragging(false),
        onDrop: (paths) => {
          setIsDragging(false);
          if (paths.length > 0) {
            onOpenCreateShare(paths[0]);
          }
        },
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
  }, [onOpenCreateShare]);

  const handlePickFolder = async () => {
    try {
      const picked = await api.pickDirectory();
      if (picked) {
        onOpenCreateShare(picked);
      }
    } catch (err) {
      onToast("error", extractErrorMessage(err));
    }
  };

  const handleToggleShare = async (share: LocalShareView) => {
    const nextEnabled = !share.enabled;
    setBusyIds((prev) => ({ ...prev, [share.shareId]: true }));
    try {
      await api.toggleLocalShare(share.shareId, nextEnabled);
      await onRefreshState();
      onToast(
        "success",
        fmt(nextEnabled ? t.shares.toast.enabled : t.shares.toast.disabled, {
          name: share.name,
        })
      );
    } catch (err) {
      onToast("error", extractErrorMessage(err));
    } finally {
      setBusyIds((prev) => ({ ...prev, [share.shareId]: false }));
    }
  };

  const handleDeleteShare = async (share: LocalShareView) => {
    setBusyIds((prev) => ({ ...prev, [share.shareId]: true }));
    try {
      await api.removeLocalShare(share.shareId);
      setConfirmDeleteId(null);
      await onRefreshState();
      onToast("info", fmt(t.shares.toast.removed, { name: share.name }));
    } catch (err) {
      onToast("error", extractErrorMessage(err));
    } finally {
      setBusyIds((prev) => ({ ...prev, [share.shareId]: false }));
    }
  };

  const sharedPathKeys = new Set(shares.map((s) => normalizePathKey(s.path)));

  return (
    <div className="relative space-y-6">
      {/* Drag-and-drop overlay */}
      {isDragging && (
        <div className="fixed inset-0 z-40 flex items-center justify-center bg-teal-950/35 p-6 backdrop-blur-[3px]">
          <div className="flex max-w-md flex-col items-center rounded-3xl border-2 border-dashed border-teal-400 bg-white/95 px-10 py-10 text-center shadow-2xl dark:bg-[#191C23]/95">
            <div className="flex h-14 w-14 items-center justify-center rounded-2xl bg-teal-500/15 text-teal-600 dark:text-teal-400">
              <Upload className="h-7 w-7" />
            </div>
            <h3 className="mt-4 text-base font-semibold text-slate-900 dark:text-white">
              {t.shares.dropOverlayTitle}
            </h3>
            <p className="mt-1 text-xs text-slate-500 dark:text-slate-400">
              {t.shares.dropOverlayDesc}
            </p>
          </div>
        </div>
      )}

      {/* Header */}
      <div className="flex flex-col gap-3 sm:flex-row sm:items-end sm:justify-between">
        <div>
          <h1 className="text-xl font-semibold tracking-tight text-slate-900 dark:text-white">
            {t.shares.title}
          </h1>
          <p className="mt-1 text-xs text-slate-500 dark:text-slate-400">
            {t.shares.subtitle}
          </p>
        </div>

        <button
          type="button"
          onClick={handlePickFolder}
          className="inline-flex items-center gap-1.5 self-start rounded-xl bg-teal-600 px-3.5 py-2 text-xs font-semibold text-white shadow-xs transition-colors hover:bg-teal-700 sm:self-auto dark:bg-teal-500 dark:text-slate-950 dark:hover:bg-teal-400"
        >
          <FolderPlus className="h-4 w-4" />
          {t.shares.pickFolder}
        </button>
      </div>

      {/* Quick-pick Local Drives Bar */}
      {!isMac && drives.length > 0 && (
        <section className="space-y-2.5">
          <div className="flex items-baseline justify-between">
            <h2 className="text-xs font-semibold tracking-wider text-slate-500 uppercase dark:text-slate-400">
              {t.shares.quickDrives}
            </h2>
            <span className="text-[11px] text-slate-400 dark:text-slate-500">
              {t.shares.quickDrivesHint}
            </span>
          </div>

          <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2 lg:grid-cols-3">
            {drives.map((drive) => {
              const usedBytes = Math.max(0, drive.totalBytes - drive.freeBytes);
              const usedPct =
                drive.totalBytes > 0
                  ? Math.min(100, Math.round((usedBytes / drive.totalBytes) * 100))
                  : 0;
              const alreadyShared = sharedPathKeys.has(
                normalizePathKey(drive.path)
              );
              const driveName = drive.label
                ? `${drive.label} (${drive.letter}:)`
                : `${drive.letter}:`;

              return (
                <button
                  key={drive.path}
                  type="button"
                  onClick={() =>
                    onOpenCreateShare(
                      drive.path,
                      drive.label
                        ? `${drive.label} (${drive.letter}盘)`
                        : `${drive.letter} 盘`
                    )
                  }
                  className="group flex flex-col rounded-2xl border border-slate-200/85 bg-white p-3.5 text-left shadow-2xs transition-all hover:border-teal-500/50 hover:shadow-sm dark:border-white/[0.08] dark:bg-[#191C23] dark:hover:border-teal-400/40"
                >
                  <div className="flex items-center justify-between gap-2">
                    <div className="flex min-w-0 items-center gap-2.5">
                      <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-slate-100 text-slate-600 transition-colors group-hover:bg-teal-500/12 group-hover:text-teal-600 dark:bg-white/[0.06] dark:text-slate-300 dark:group-hover:bg-teal-400/15 dark:group-hover:text-teal-400">
                        <HardDrive className="h-4 w-4" />
                      </div>
                      <span className="truncate text-[13px] font-semibold text-slate-800 dark:text-slate-100">
                        {driveName}
                      </span>
                    </div>

                    {alreadyShared ? (
                      <span className="inline-flex shrink-0 items-center gap-1 rounded-full bg-emerald-500/12 px-2 py-0.5 text-[10.5px] font-medium text-emerald-700 dark:bg-emerald-400/15 dark:text-emerald-300">
                        <Check className="h-3 w-3" />
                        {t.shares.sharedBadge}
                      </span>
                    ) : (
                      <span className="shrink-0 text-[11px] font-medium text-teal-600 opacity-0 transition-opacity group-hover:opacity-100 dark:text-teal-400">
                        + {t.shares.shareWholeDrive}
                      </span>
                    )}
                  </div>

                  {/* Capacity progress bar */}
                  <div className="mt-3 h-1.5 w-full overflow-hidden rounded-full bg-slate-100 dark:bg-white/[0.08]">
                    <div
                      className={`h-full rounded-full transition-all ${
                        usedPct > 88
                          ? "bg-amber-500"
                          : "bg-teal-500 dark:bg-teal-400"
                      }`}
                      style={{ width: `${usedPct}%` }}
                    />
                  </div>

                  <div className="tabular-nums mt-1.5 text-[11px] text-slate-500 dark:text-slate-400">
                    {fmt(t.shares.freeOf, {
                      free: formatBytes(drive.freeBytes),
                      total: formatBytes(drive.totalBytes),
                    })}
                  </div>
                </button>
              );
            })}
          </div>
        </section>
      )}

      {/* Active Shares List */}
      <section className="space-y-3">
        <div className="flex items-center justify-between">
          <h2 className="text-xs font-semibold tracking-wider text-slate-500 uppercase dark:text-slate-400">
            {t.shares.activeSharesTitle}
          </h2>
          {shares.length > 0 && (
            <span className="tabular-nums text-[11px] font-medium text-slate-400 dark:text-slate-500">
              {shares.length}
            </span>
          )}
        </div>

        {shares.length === 0 ? (
          <div className="flex flex-col items-center justify-center rounded-2xl border border-dashed border-slate-300/90 bg-white/70 px-6 py-12 text-center dark:border-white/10 dark:bg-[#191C23]/60">
            <div className="flex h-12 w-12 items-center justify-center rounded-2xl bg-teal-500/10 text-teal-600 dark:bg-teal-400/12 dark:text-teal-400">
              <FolderPlus className="h-6 w-6" />
            </div>
            <h3 className="mt-4 text-sm font-semibold text-slate-800 dark:text-slate-100">
              {t.shares.emptyTitle}
            </h3>
            <p className="mt-1.5 max-w-md text-xs leading-relaxed text-slate-500 dark:text-slate-400">
              {isMac ? t.shares.macEmpty : t.shares.emptyDesc}
            </p>
            <button
              type="button"
              onClick={handlePickFolder}
              className="mt-5 inline-flex items-center gap-1.5 rounded-xl bg-teal-600 px-4 py-2 text-xs font-semibold text-white transition-colors hover:bg-teal-700 dark:bg-teal-500 dark:text-slate-950 dark:hover:bg-teal-400"
            >
              <FolderPlus className="h-3.5 w-3.5" />
              {t.shares.pickFolder}
            </button>
          </div>
        ) : (
          <div className="grid gap-3">
            {shares.map((share) => {
              const busy = Boolean(busyIds[share.shareId]);
              const isConfirmingDelete = confirmDeleteId === share.shareId;

              return (
                <div
                  key={share.shareId}
                  className="rounded-2xl border border-slate-200/85 bg-white p-4 shadow-2xs transition-all hover:border-slate-300/90 dark:border-white/[0.08] dark:bg-[#191C23] dark:hover:border-white/[0.14]"
                >
                  <div className="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
                    <div className="flex min-w-0 items-center gap-3.5">
                      <div
                        className={`flex h-10 w-10 shrink-0 items-center justify-center rounded-xl transition-colors ${
                          share.running
                            ? "bg-teal-500/12 text-teal-600 dark:bg-teal-400/15 dark:text-teal-400"
                            : "bg-slate-100 text-slate-400 dark:bg-white/[0.06] dark:text-slate-500"
                        }`}
                      >
                        <Folder className="h-5 w-5" />
                      </div>

                      <div className="min-w-0 flex-1">
                        <div className="flex flex-wrap items-center gap-2">
                          <span className="truncate text-[14.5px] font-semibold text-slate-900 dark:text-white">
                            {share.name}
                          </span>
                          <span
                            className={`rounded-md px-1.5 py-0.5 text-[10.5px] font-medium ${
                              share.readOnly
                                ? "bg-slate-100 text-slate-600 dark:bg-white/[0.08] dark:text-slate-300"
                                : "bg-teal-500/12 text-teal-700 dark:bg-teal-400/15 dark:text-teal-300"
                            }`}
                          >
                            {share.readOnly ? t.common.readOnly : t.common.readWrite}
                          </span>

                          {/* Live running status dot + SFTP port tooltip */}
                          <span
                            title={
                              share.sftpPort
                                ? fmt(t.shares.sftpPortTooltip, {
                                    port: share.sftpPort,
                                  })
                                : undefined
                            }
                            className={`inline-flex items-center gap-1.5 rounded-full px-2 py-0.5 text-[11px] font-medium ${
                              share.error
                                ? "bg-rose-500/12 text-rose-700 dark:bg-rose-400/15 dark:text-rose-300"
                                : share.running
                                  ? "bg-emerald-500/12 text-emerald-700 dark:bg-emerald-400/15 dark:text-emerald-300"
                                  : "bg-slate-200/75 text-slate-500 dark:bg-white/[0.08] dark:text-slate-400"
                            }`}
                          >
                            <span
                              className={`h-1.5 w-1.5 rounded-full ${
                                share.error
                                  ? "bg-rose-500"
                                  : share.running
                                    ? "bg-emerald-500"
                                    : "bg-slate-400"
                              }`}
                            />
                            {share.error
                              ? t.shares.errorState
                              : share.running
                                ? t.shares.running
                                : t.shares.stopped}
                            {share.running && share.sftpPort && (
                              <span className="tabular-nums opacity-70">
                                :{share.sftpPort}
                              </span>
                            )}
                          </span>
                        </div>

                        <div className="mt-1 truncate text-xs text-slate-500 dark:text-slate-400">
                          {share.path}
                        </div>

                        {share.error && (
                          <div className="mt-1 flex items-center gap-1 text-[11.5px] text-rose-600 dark:text-rose-400">
                            <AlertCircle className="h-3.5 w-3.5 shrink-0" />
                            <span className="truncate">{share.error}</span>
                          </div>
                        )}
                      </div>
                    </div>

                    {/* Controls: toggle switch, edit, delete */}
                    <div className="flex shrink-0 items-center gap-2 self-end sm:self-center">
                      <button
                        type="button"
                        role="switch"
                        aria-checked={share.enabled}
                        disabled={busy}
                        onClick={() => handleToggleShare(share)}
                        className={`relative inline-flex h-6 w-11 shrink-0 cursor-pointer items-center rounded-full transition-colors disabled:opacity-50 ${
                          share.enabled
                            ? "bg-teal-600 dark:bg-teal-500"
                            : "bg-slate-300 dark:bg-white/15"
                        }`}
                      >
                        <span
                          className={`inline-block h-4.5 w-4.5 transform rounded-full bg-white shadow-xs transition-transform ${
                            share.enabled ? "translate-x-[22px]" : "translate-x-[3px]"
                          }`}
                        />
                      </button>

                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => onOpenEditShare(share)}
                        title={t.common.edit}
                        className="rounded-xl p-2 text-slate-500 transition-colors hover:bg-slate-100 hover:text-slate-800 disabled:opacity-50 dark:text-slate-400 dark:hover:bg-white/[0.08] dark:hover:text-slate-100"
                      >
                        <Pencil className="h-4 w-4" />
                      </button>

                      <button
                        type="button"
                        disabled={busy}
                        onClick={() =>
                          setConfirmDeleteId(
                            isConfirmingDelete ? null : share.shareId
                          )
                        }
                        title={t.common.delete}
                        className="rounded-xl p-2 text-slate-400 transition-colors hover:bg-rose-50 hover:text-rose-600 disabled:opacity-50 dark:hover:bg-rose-500/10 dark:hover:text-rose-400"
                      >
                        <Trash2 className="h-4 w-4" />
                      </button>
                    </div>
                  </div>

                  {/* Inline delete confirmation */}
                  {isConfirmingDelete && (
                    <div className="mt-3 flex flex-wrap items-center justify-between gap-2 rounded-xl border border-rose-500/20 bg-rose-500/[0.07] px-3.5 py-2.5 text-xs text-rose-700 dark:text-rose-300">
                      <span>
                        {fmt(t.shares.deleteConfirm, { name: share.name })}
                      </span>
                      <div className="flex items-center gap-2">
                        <button
                          type="button"
                          onClick={() => setConfirmDeleteId(null)}
                          className="rounded-lg px-2.5 py-1 font-medium text-slate-600 hover:bg-white/70 dark:text-slate-300 dark:hover:bg-white/10"
                        >
                          {t.common.cancel}
                        </button>
                        <button
                          type="button"
                          disabled={busy}
                          onClick={() => handleDeleteShare(share)}
                          className="rounded-lg bg-rose-600 px-2.5 py-1 font-semibold text-white hover:bg-rose-700 disabled:opacity-50"
                        >
                          {t.common.delete}
                        </button>
                      </div>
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
