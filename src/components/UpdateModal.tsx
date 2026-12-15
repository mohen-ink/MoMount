import { useEffect, useState } from "react";
import {
  X,
  Download,
  ExternalLink,
  AlertCircle,
  Sparkles,
  ArrowRight,
  Loader2,
} from "lucide-react";
import { useI18n, formatBytes } from "../i18n";
import { api, extractErrorMessage } from "../services/api";
import type { UpdateCheckResult, UpdateProgress } from "../types/ipc";

interface UpdateModalProps {
  open: boolean;
  update: UpdateCheckResult | null;
  onClose: () => void;
}

function renderInlineMarkdown(text: string) {
  const tokens = text.split(/(`[^`]+`|\*\*[^*]+\*\*)/g);
  return tokens.map((token, idx) => {
    if (token.startsWith("`") && token.endsWith("`") && token.length > 2) {
      return (
        <code
          key={idx}
          className="rounded bg-slate-200/80 px-1 py-0.5 font-mono text-[11px] text-slate-800 dark:bg-white/10 dark:text-slate-200"
        >
          {token.slice(1, -1)}
        </code>
      );
    }
    if (token.startsWith("**") && token.endsWith("**") && token.length > 4) {
      return (
        <strong
          key={idx}
          className="font-semibold text-slate-900 dark:text-white"
        >
          {token.slice(2, -2)}
        </strong>
      );
    }
    return <span key={idx}>{token}</span>;
  });
}

function ChangelogContent({ markdown }: { markdown: string }) {
  const lines = markdown.replace(/\r\n/g, "\n").split("\n");
  return (
    <div className="space-y-1.5 text-[12.5px] leading-relaxed text-slate-600 dark:text-slate-300">
      {lines.map((rawLine, idx) => {
        const line = rawLine.trim();
        if (!line) {
          return <div key={idx} className="h-1" />;
        }
        if (line.startsWith("### ")) {
          return (
            <h4
              key={idx}
              className="pt-1.5 text-xs font-semibold text-slate-900 first:pt-0 dark:text-slate-100"
            >
              {line.slice(4)}
            </h4>
          );
        }
        if (line.startsWith("## ")) {
          return (
            <h3
              key={idx}
              className="pt-1.5 text-[13px] font-semibold text-slate-900 first:pt-0 dark:text-white"
            >
              {line.slice(3)}
            </h3>
          );
        }
        if (line.startsWith("- ") || line.startsWith("* ")) {
          return (
            <div key={idx} className="flex items-start gap-2 pl-0.5">
              <span className="mt-2 h-1.5 w-1.5 shrink-0 rounded-full bg-teal-500/80 dark:bg-teal-400/80" />
              <span className="min-w-0 flex-1">
                {renderInlineMarkdown(line.slice(2))}
              </span>
            </div>
          );
        }
        return <p key={idx}>{renderInlineMarkdown(line)}</p>;
      })}
    </div>
  );
}

export function UpdateModal({ open, update, onClose }: UpdateModalProps) {
  const { t, fmt } = useI18n();
  const [updating, setUpdating] = useState(false);
  const [progress, setProgress] = useState<UpdateProgress | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  useEffect(() => {
    if (!open) return;
    setErrorMsg(null);
    setProgress(null);
    setUpdating(false);
  }, [open, update?.latestVersion]);

  useEffect(() => {
    if (!open) return;
    let active = true;
    let unlisten: (() => void) | null = null;

    api
      .onUpdateProgress((p) => {
        if (!active) return;
        setProgress(p);
        if (p.stage === "error") {
          setUpdating(false);
          setErrorMsg(p.message || t.modals.update.stageError);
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
  }, [open, t.modals.update.stageError]);

  useEffect(() => {
    if (!open) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !updating) onClose();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, updating, onClose]);

  if (!open || !update) return null;

  const handleStartUpdate = async () => {
    if (!update.downloadUrl) {
      await api.openExternalUrl(update.releaseUrl).catch(() => {});
      return;
    }

    setErrorMsg(null);
    setUpdating(true);
    setProgress({
      stage: "downloading",
      percent: 2,
      downloadedBytes: 0,
      totalBytes: update.assetSize ?? 0,
      message: t.modals.update.stageDownloading,
    });

    try {
      await api.downloadAndInstallUpdate(update);
    } catch (err) {
      setUpdating(false);
      setErrorMsg(extractErrorMessage(err));
      setProgress(null);
    }
  };

  const handleOpenGithub = async () => {
    await api.openExternalUrl(update.releaseUrl).catch(() => {});
  };

  const isDmg = update.assetName?.toLowerCase().endsWith(".dmg");
  const publishedDate = update.publishedAt
    ? new Date(update.publishedAt).toLocaleDateString()
    : null;

  const stageLabel = (() => {
    if (!progress) return "";
    if (progress.stage === "downloading") return t.modals.update.stageDownloading;
    if (progress.stage === "verifying") return t.modals.update.stageVerifying;
    if (progress.stage === "installing") {
      return isDmg ? t.modals.update.stageOpeningDmg : t.modals.update.stageInstalling;
    }
    return progress.message;
  })();

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-slate-950/45 p-4 backdrop-blur-[2px]">
      <div className="animate-modal-in flex max-h-[85vh] w-full max-w-lg flex-col rounded-2xl border border-slate-200/90 bg-white p-6 shadow-2xl dark:border-white/10 dark:bg-[#191C23]">
        {/* Header */}
        <div className="flex items-start justify-between gap-3">
          <div className="flex items-center gap-3">
            <div className="flex h-10 w-10 shrink-0 items-center justify-center rounded-xl bg-teal-500/12 text-teal-600 dark:bg-teal-400/15 dark:text-teal-400">
              <Sparkles className="h-5 w-5" />
            </div>
            <div>
              <h2 className="text-[16px] font-semibold text-slate-900 dark:text-white">
                {t.modals.update.title}
              </h2>
              <p className="mt-0.5 text-xs text-slate-500 dark:text-slate-400">
                {isDmg ? t.modals.update.subtitleDmg : t.modals.update.subtitle}
              </p>
            </div>
          </div>

          <button
            type="button"
            disabled={updating}
            onClick={onClose}
            className="rounded-lg p-1.5 text-slate-400 transition-colors hover:bg-slate-100 hover:text-slate-600 disabled:opacity-40 dark:hover:bg-white/10 dark:hover:text-slate-200"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {/* Version diff strip */}
        <div className="mt-4 flex flex-wrap items-center justify-between gap-2 rounded-xl border border-slate-200/80 bg-[#F6F7F9] px-4 py-3 dark:border-white/[0.07] dark:bg-[#13161C]">
          <div className="flex items-center gap-2.5 text-xs">
            <span className="tabular-nums rounded-lg bg-slate-200/80 px-2 py-1 font-semibold text-slate-700 dark:bg-white/10 dark:text-slate-300">
              v{update.currentVersion}
            </span>
            <ArrowRight className="h-3.5 w-3.5 text-slate-400" />
            <span className="tabular-nums rounded-lg bg-teal-600 px-2.5 py-1 font-semibold text-white dark:bg-teal-500 dark:text-slate-950">
              v{update.latestVersion}
            </span>
          </div>

          <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-[11px] text-slate-500 dark:text-slate-400">
            {update.assetSize ? (
              <span className="tabular-nums">
                {fmt(t.modals.update.packageSize, {
                  size: formatBytes(update.assetSize),
                })}
              </span>
            ) : null}
            {publishedDate ? (
              <span className="tabular-nums">
                {fmt(t.modals.update.publishedAt, { date: publishedDate })}
              </span>
            ) : null}
          </div>
        </div>

        {/* Changelog body */}
        <div className="mt-4 flex min-h-0 flex-1 flex-col">
          <div className="mb-2 text-xs font-semibold tracking-wider text-slate-500 uppercase dark:text-slate-400">
            {t.modals.update.changelogTitle}
          </div>
          <div className="max-h-56 overflow-y-auto rounded-xl border border-slate-200/80 bg-[#F6F7F9] p-4 dark:border-white/[0.07] dark:bg-[#13161C]">
            {update.releaseNotes.trim() ? (
              <ChangelogContent markdown={update.releaseNotes} />
            ) : (
              <p className="text-xs text-slate-500 dark:text-slate-400">
                {t.modals.update.noChangelog}
              </p>
            )}
          </div>
        </div>

        {/* Progress indicator */}
        {progress && (
          <div className="mt-4 rounded-xl border border-teal-500/20 bg-teal-500/[0.06] p-3.5 dark:bg-teal-400/[0.08]">
            <div className="flex items-center justify-between text-xs font-medium text-teal-800 dark:text-teal-200">
              <span className="truncate pr-2">{stageLabel}</span>
              <span className="tabular-nums shrink-0">{progress.percent}%</span>
            </div>
            <div className="mt-2 h-2 w-full overflow-hidden rounded-full bg-teal-500/15">
              <div
                className="h-full rounded-full bg-teal-600 transition-all duration-300 dark:bg-teal-400"
                style={{
                  width: `${Math.min(100, Math.max(3, progress.percent))}%`,
                }}
              />
            </div>
            {progress.message && progress.message !== stageLabel && (
              <p className="tabular-nums mt-1.5 truncate text-[11px] text-teal-700/80 dark:text-teal-300/75">
                {progress.message}
              </p>
            )}
          </div>
        )}

        {/* Error message */}
        {errorMsg && (
          <div className="mt-4 flex items-start gap-2 rounded-xl border border-rose-500/25 bg-rose-500/10 px-3.5 py-2.5 text-xs text-rose-700 dark:text-rose-300">
            <AlertCircle className="mt-0.5 h-4 w-4 shrink-0" />
            <span className="break-words">{errorMsg}</span>
          </div>
        )}

        {/* Footer actions */}
        <div className="mt-5 flex flex-wrap items-center justify-between gap-2.5">
          <button
            type="button"
            onClick={handleOpenGithub}
            className="inline-flex items-center gap-1.5 rounded-xl px-2.5 py-2 text-xs font-medium text-slate-600 transition-colors hover:bg-slate-100 hover:text-slate-900 dark:text-slate-400 dark:hover:bg-white/[0.07] dark:hover:text-slate-100"
          >
            <ExternalLink className="h-3.5 w-3.5" />
            {t.modals.update.openGithub}
          </button>

          <div className="flex items-center gap-2">
            <button
              type="button"
              disabled={updating}
              onClick={onClose}
              className="rounded-xl border border-slate-200 bg-white px-3.5 py-2 text-xs font-medium text-slate-700 transition-colors hover:bg-slate-50 disabled:opacity-50 dark:border-white/10 dark:bg-white/[0.04] dark:text-slate-200 dark:hover:bg-white/[0.08]"
            >
              {t.modals.update.later}
            </button>

            <button
              type="button"
              disabled={updating}
              onClick={handleStartUpdate}
              className="inline-flex items-center gap-1.5 rounded-xl bg-teal-600 px-4 py-2 text-xs font-semibold text-white shadow-xs transition-colors hover:bg-teal-700 disabled:opacity-60 dark:bg-teal-500 dark:text-slate-950 dark:hover:bg-teal-400"
            >
              {updating ? (
                <>
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  {t.modals.update.updating}
                </>
              ) : (
                <>
                  <Download className="h-3.5 w-3.5" />
                  {t.modals.update.updateNow}
                </>
              )}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
