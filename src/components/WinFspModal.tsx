import { useEffect, useRef, useState } from "react";
import {
  X,
  Download,
  RefreshCw,
  CheckCircle2,
  AlertCircle,
  HardDriveDownload,
  ShieldCheck,
} from "lucide-react";
import { useI18n } from "../i18n";
import { api, extractErrorMessage } from "../services/api";
import type { SystemStatus, WinFspInstallProgress } from "../types/ipc";

interface WinFspModalProps {
  open: boolean;
  systemStatus: SystemStatus;
  onClose: () => void;
  onInstalled: () => void;
}

export function WinFspModal({
  open,
  systemStatus,
  onClose,
  onInstalled,
}: WinFspModalProps) {
  const { t, fmt } = useI18n();
  const [installing, setInstalling] = useState(false);
  const [checking, setChecking] = useState(false);
  const [progress, setProgress] = useState<WinFspInstallProgress | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [infoMsg, setInfoMsg] = useState<string | null>(null);

  const onInstalledRef = useRef(onInstalled);
  onInstalledRef.current = onInstalled;
  const stageErrorRef = useRef(t.modals.winfsp.stageError);
  stageErrorRef.current = t.modals.winfsp.stageError;

  useEffect(() => {
    if (!open) return;
    setErrorMsg(null);
    setInfoMsg(null);
    setProgress(null);
    setInstalling(false);
  }, [open]);

  useEffect(() => {
    if (!open) return;
    let active = true;
    let unlisten: (() => void) | null = null;
    api
      .onWinFspInstallProgress((p) => {
        if (!active) return;
        setProgress(p);
        if (p.stage === "done") {
          setInstalling(false);
          onInstalledRef.current();
        } else if (p.stage === "error") {
          setInstalling(false);
          setErrorMsg(p.message || stageErrorRef.current);
        }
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
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !installing) onClose();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, installing, onClose]);

  if (!open) return null;

  const handleInstall = async () => {
    setErrorMsg(null);
    setInfoMsg(null);
    setInstalling(true);
    setProgress({
      stage: "installing",
      progress: 20,
      message: t.modals.winfsp.stageInstalling,
    });
    try {
      await api.installWinFsp();
      const status = await api.getSystemStatus();
      if (status.winfspInstalled) {
        setProgress({
          stage: "done",
          progress: 100,
          message: t.modals.winfsp.stageDone,
        });
        onInstalled();
      }
    } catch (err) {
      setErrorMsg(extractErrorMessage(err));
      setProgress(null);
    } finally {
      setInstalling(false);
    }
  };

  const handleRecheck = async () => {
    setChecking(true);
    setErrorMsg(null);
    setInfoMsg(null);
    try {
      const status = await api.getSystemStatus();
      if (status.winfspInstalled) {
        setInfoMsg(
          fmt(t.modals.winfsp.alreadyInstalled, {
            version: status.winfspVersion ?? "OK",
          })
        );
        onInstalled();
      } else {
        setInfoMsg(t.modals.winfsp.recheckNotFound);
      }
    } catch (err) {
      setErrorMsg(extractErrorMessage(err));
    } finally {
      setChecking(false);
    }
  };

  const stageLabel = (() => {
    if (!progress) return "";
    if (progress.stage === "downloading") return t.modals.winfsp.stageDownloading;
    if (progress.stage === "installing") return t.modals.winfsp.stageInstalling;
    if (progress.stage === "done") return t.modals.winfsp.stageDone;
    return progress.message;
  })();

  const isDone = systemStatus.winfspInstalled || progress?.stage === "done";

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-slate-950/45 p-4 backdrop-blur-[2px]">
      <div className="animate-modal-in w-full max-w-md rounded-2xl border border-slate-200/90 bg-white p-6 shadow-2xl dark:border-white/10 dark:bg-[#191C23]">
        <div className="flex items-start justify-between gap-3">
          <div className="flex items-center gap-3">
            <div className="flex h-10 w-10 shrink-0 items-center justify-center rounded-xl bg-teal-500/12 text-teal-600 dark:bg-teal-400/15 dark:text-teal-400">
              <HardDriveDownload className="h-5 w-5" />
            </div>
            <div>
              <h2 className="text-[16px] font-semibold text-slate-900 dark:text-white">
                {t.modals.winfsp.title}
              </h2>
              <p className="mt-0.5 text-xs text-slate-500 dark:text-slate-400">
                {t.modals.winfsp.subtitle}
              </p>
            </div>
          </div>
          <button
            type="button"
            disabled={installing}
            onClick={onClose}
            className="rounded-lg p-1.5 text-slate-400 transition-colors hover:bg-slate-100 hover:text-slate-600 disabled:opacity-40 dark:hover:bg-white/10 dark:hover:text-slate-200"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {/* Explanation card */}
        <div className="mt-5 rounded-xl border border-slate-200/80 bg-[#F6F7F9] p-4 dark:border-white/[0.07] dark:bg-[#13161C]">
          <div className="flex items-center gap-2 text-xs font-semibold text-slate-800 dark:text-slate-200">
            <ShieldCheck className="h-4 w-4 text-teal-600 dark:text-teal-400" />
            {t.modals.winfsp.whyTitle}
          </div>
          <p className="mt-1.5 text-[12.5px] leading-relaxed text-slate-600 dark:text-slate-400">
            {t.modals.winfsp.whyDesc}
          </p>
        </div>

        {/* Progress indicator */}
        {progress && (
          <div className="mt-4 rounded-xl border border-teal-500/20 bg-teal-500/[0.06] p-3.5 dark:bg-teal-400/[0.08]">
            <div className="flex items-center justify-between text-xs font-medium text-teal-800 dark:text-teal-200">
              <span className="truncate pr-2">{stageLabel}</span>
              <span className="tabular-nums shrink-0">{progress.progress}%</span>
            </div>
            <div className="mt-2 h-2 w-full overflow-hidden rounded-full bg-teal-500/15">
              <div
                className="h-full rounded-full bg-teal-600 transition-all duration-300 dark:bg-teal-400"
                style={{ width: `${Math.min(100, Math.max(4, progress.progress))}%` }}
              />
            </div>
            {progress.message && progress.message !== stageLabel && (
              <p className="mt-1.5 truncate text-[11px] text-teal-700/80 dark:text-teal-300/75">
                {progress.message}
              </p>
            )}
          </div>
        )}

        {/* Installed banner */}
        {isDone && !errorMsg && (
          <div className="mt-4 flex items-center gap-2 rounded-xl border border-emerald-500/25 bg-emerald-500/10 px-3.5 py-2.5 text-xs font-medium text-emerald-700 dark:text-emerald-300">
            <CheckCircle2 className="h-4 w-4 shrink-0" />
            <span>
              {fmt(t.modals.winfsp.alreadyInstalled, {
                version: systemStatus.winfspVersion ?? "OK",
              })}
            </span>
          </div>
        )}

        {/* Info message */}
        {infoMsg && !isDone && (
          <div className="mt-4 rounded-xl border border-amber-500/25 bg-amber-500/10 px-3.5 py-2.5 text-xs text-amber-800 dark:text-amber-300">
            {infoMsg}
          </div>
        )}

        {/* Error message */}
        {errorMsg && (
          <div className="mt-4 flex items-start gap-2 rounded-xl border border-rose-500/25 bg-rose-500/10 px-3.5 py-2.5 text-xs text-rose-700 dark:text-rose-300">
            <AlertCircle className="mt-0.5 h-4 w-4 shrink-0" />
            <span className="break-words">{errorMsg}</span>
          </div>
        )}

        {/* Actions */}
        <div className="mt-6 flex items-center justify-end gap-2.5">
          <button
            type="button"
            disabled={installing || checking}
            onClick={handleRecheck}
            className="inline-flex items-center gap-1.5 rounded-xl border border-slate-200 bg-white px-3.5 py-2 text-xs font-medium text-slate-700 transition-colors hover:bg-slate-50 disabled:opacity-50 dark:border-white/10 dark:bg-white/[0.04] dark:text-slate-200 dark:hover:bg-white/[0.08]"
          >
            <RefreshCw className={`h-3.5 w-3.5 ${checking ? "animate-spin" : ""}`} />
            {t.modals.winfsp.recheckBtn}
          </button>

          {isDone ? (
            <button
              type="button"
              onClick={onClose}
              className="inline-flex items-center gap-1.5 rounded-xl bg-teal-600 px-4 py-2 text-xs font-semibold text-white shadow-xs transition-colors hover:bg-teal-700 dark:bg-teal-500 dark:text-slate-950 dark:hover:bg-teal-400"
            >
              {t.common.close}
            </button>
          ) : (
            <button
              type="button"
              disabled={installing}
              onClick={handleInstall}
              className="inline-flex items-center gap-1.5 rounded-xl bg-teal-600 px-4 py-2 text-xs font-semibold text-white shadow-xs transition-colors hover:bg-teal-700 disabled:opacity-60 dark:bg-teal-500 dark:text-slate-950 dark:hover:bg-teal-400"
            >
              <Download className="h-3.5 w-3.5" />
              {installing ? t.modals.winfsp.installing : t.modals.winfsp.installBtn}
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
