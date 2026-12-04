import { useEffect, useState } from "react";
import { X, Globe, AlertCircle, Loader2 } from "lucide-react";
import { useI18n } from "../i18n";
import { api, extractErrorMessage } from "../services/api";
import type { PeerView } from "../types/ipc";

interface ManualPeerModalProps {
  open: boolean;
  onClose: () => void;
  onAdded: (peer: PeerView) => void;
}

export function ManualPeerModal({
  open,
  onClose,
  onAdded,
}: ManualPeerModalProps) {
  const { t } = useI18n();
  const [host, setHost] = useState("");
  const [port, setPort] = useState("45821");
  const [submitting, setSubmitting] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  useEffect(() => {
    if (!open) return;
    setHost("");
    setPort("45821");
    setErrorMsg(null);
    setSubmitting(false);
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !submitting) onClose();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, submitting, onClose]);

  if (!open) return null;

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);

    const trimmedHost = host.trim();
    if (!trimmedHost) {
      setErrorMsg(t.modals.manualPeer.errorHostRequired);
      return;
    }

    const parsedPort = port.trim() ? Number(port.trim()) : undefined;
    if (
      parsedPort !== undefined &&
      (!Number.isInteger(parsedPort) || parsedPort < 1 || parsedPort > 65535)
    ) {
      setErrorMsg("1 - 65535");
      return;
    }

    setSubmitting(true);
    try {
      const peer = await api.addManualPeer(trimmedHost, parsedPort);
      onAdded(peer);
    } catch (err) {
      const detail = extractErrorMessage(err);
      setErrorMsg(
        detail ? `${t.modals.manualPeer.errorUnreachable} (${detail})` : t.modals.manualPeer.errorUnreachable
      );
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-slate-950/45 p-4 backdrop-blur-[2px]">
      <div className="animate-modal-in w-full max-w-md rounded-2xl border border-slate-200/90 bg-white p-6 shadow-2xl dark:border-white/10 dark:bg-[#191C23]">
        <div className="flex items-start justify-between gap-3">
          <div className="flex items-center gap-3">
            <div className="flex h-10 w-10 shrink-0 items-center justify-center rounded-xl bg-teal-500/12 text-teal-600 dark:bg-teal-400/15 dark:text-teal-400">
              <Globe className="h-5 w-5" />
            </div>
            <div>
              <h2 className="text-[16px] font-semibold text-slate-900 dark:text-white">
                {t.modals.manualPeer.title}
              </h2>
              <p className="mt-0.5 text-xs text-slate-500 dark:text-slate-400">
                {t.modals.manualPeer.desc}
              </p>
            </div>
          </div>
          <button
            type="button"
            disabled={submitting}
            onClick={onClose}
            className="rounded-lg p-1.5 text-slate-400 transition-colors hover:bg-slate-100 hover:text-slate-600 disabled:opacity-40 dark:hover:bg-white/10 dark:hover:text-slate-200"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <form onSubmit={handleSubmit} className="mt-5 space-y-4">
          <div>
            <label className="mb-1.5 block text-xs font-medium text-slate-700 dark:text-slate-300">
              {t.modals.manualPeer.hostLabel}
            </label>
            <input
              type="text"
              value={host}
              onChange={(e) => {
                setHost(e.target.value);
                if (errorMsg) setErrorMsg(null);
              }}
              autoFocus
              placeholder={t.modals.manualPeer.hostPlaceholder}
              className="tabular-nums w-full rounded-xl border border-slate-200 bg-white px-3.5 py-2.5 text-sm text-slate-900 placeholder:text-slate-400 focus:border-teal-500 focus:ring-2 focus:ring-teal-500/20 focus:outline-none dark:border-white/10 dark:bg-[#13161C] dark:text-white dark:placeholder:text-slate-500 dark:focus:border-teal-400"
            />
          </div>

          <div>
            <label className="mb-1.5 block text-xs font-medium text-slate-700 dark:text-slate-300">
              {t.modals.manualPeer.portLabel}
            </label>
            <input
              type="number"
              min={1}
              max={65535}
              value={port}
              onChange={(e) => setPort(e.target.value)}
              placeholder={t.modals.manualPeer.portPlaceholder}
              className="tabular-nums w-full rounded-xl border border-slate-200 bg-white px-3.5 py-2 text-sm text-slate-900 placeholder:text-slate-400 focus:border-teal-500 focus:ring-2 focus:ring-teal-500/20 focus:outline-none dark:border-white/10 dark:bg-[#13161C] dark:text-white dark:placeholder:text-slate-500 dark:focus:border-teal-400"
            />
          </div>

          {submitting && (
            <div className="flex items-center gap-2 rounded-xl border border-teal-500/20 bg-teal-500/[0.06] px-3 py-2.5 text-xs text-teal-700 dark:text-teal-300">
              <Loader2 className="h-3.5 w-3.5 animate-spin shrink-0" />
              <span>{t.modals.manualPeer.testing}</span>
            </div>
          )}

          {errorMsg && (
            <div className="flex items-start gap-2 rounded-xl border border-rose-500/25 bg-rose-500/10 px-3 py-2.5 text-xs text-rose-700 dark:text-rose-300">
              <AlertCircle className="mt-0.5 h-4 w-4 shrink-0" />
              <span className="break-words">{errorMsg}</span>
            </div>
          )}

          <div className="flex items-center justify-end gap-2.5 pt-2">
            <button
              type="button"
              disabled={submitting}
              onClick={onClose}
              className="rounded-xl border border-slate-200 bg-white px-4 py-2 text-xs font-medium text-slate-700 transition-colors hover:bg-slate-50 disabled:opacity-50 dark:border-white/10 dark:bg-white/[0.04] dark:text-slate-200 dark:hover:bg-white/[0.08]"
            >
              {t.common.cancel}
            </button>
            <button
              type="submit"
              disabled={submitting}
              className="inline-flex items-center gap-1.5 rounded-xl bg-teal-600 px-4 py-2 text-xs font-semibold text-white shadow-xs transition-colors hover:bg-teal-700 disabled:opacity-60 dark:bg-teal-500 dark:text-slate-950 dark:hover:bg-teal-400"
            >
              {submitting && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
              {t.modals.manualPeer.submit}
            </button>
          </div>
        </form>
      </div>
    </div>
  );
}
