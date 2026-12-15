import { useEffect, useState } from "react";
import {
  X,
  FolderOpen,
  Lock,
  Eye,
  EyeOff,
  AlertCircle,
  Loader2,
  Shield,
  Pencil,
} from "lucide-react";
import { useI18n } from "../i18n";
import { api, extractErrorMessage } from "../services/api";
import type { LocalShareView } from "../types/ipc";

export interface ShareModalInitial {
  mode: "create" | "edit";
  share?: LocalShareView;
  prefillPath?: string;
  prefillName?: string;
}

interface ShareModalProps {
  isMac: boolean;
  initial: ShareModalInitial | null;
  onClose: () => void;
  onSaved: (share: LocalShareView, isEdit: boolean) => void;
}

function deriveNameFromPath(path: string): string {
  const cleaned = path.replace(/[\\/]+$/, "");
  if (/^[A-Za-z]:$/.test(cleaned)) {
    return `${cleaned[0].toUpperCase()} 盘`;
  }
  const parts = cleaned.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] ?? "";
}

export function ShareModal({ isMac, initial, onClose, onSaved }: ShareModalProps) {
  const { t } = useI18n();
  const [path, setPath] = useState("");
  const [name, setName] = useState("");
  const [password, setPassword] = useState("");
  const [showPassword, setShowPassword] = useState(false);
  const [readOnly, setReadOnly] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  useEffect(() => {
    if (!initial) return;
    setErrorMsg(null);
    setPassword("");
    setShowPassword(false);
    setSubmitting(false);

    if (initial.mode === "edit" && initial.share) {
      setPath(initial.share.path);
      setName(initial.share.name);
      setReadOnly(initial.share.readOnly);
    } else {
      const p = initial.prefillPath ?? "";
      setPath(p);
      setName(initial.prefillName ?? (p ? deriveNameFromPath(p) : ""));
      setReadOnly(false);
    }
  }, [initial]);

  useEffect(() => {
    if (!initial) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !submitting) onClose();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [initial, submitting, onClose]);

  if (!initial) return null;

  const isEdit = initial.mode === "edit";

  const handleBrowse = async () => {
    try {
      const picked = await api.pickDirectory();
      if (picked) {
        setPath(picked);
        if (!name.trim()) {
          setName(deriveNameFromPath(picked));
        }
        setErrorMsg(null);
      }
    } catch (err) {
      setErrorMsg(extractErrorMessage(err));
    }
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);

    const trimmedPath = path.trim();
    const trimmedName = name.trim();

    if (!isEdit && !trimmedPath) {
      setErrorMsg(t.modals.share.errorPathRequired);
      return;
    }
    if (!trimmedName) {
      setErrorMsg(t.modals.share.errorNameRequired);
      return;
    }
    if (!isEdit && !password.trim()) {
      setErrorMsg(t.modals.share.errorPasswordRequired);
      return;
    }

    setSubmitting(true);
    try {
      if (isEdit && initial.share) {
        const updated = await api.updateLocalShare({
          shareId: initial.share.shareId,
          name: trimmedName,
          password: password.trim() ? password : null,
          readOnly,
          enabled: initial.share.enabled,
        });
        onSaved(updated, true);
      } else {
        const created = await api.addLocalShare({
          name: trimmedName,
          path: trimmedPath,
          password,
          readOnly,
        });
        onSaved(created, false);
      }
    } catch (err) {
      setErrorMsg(extractErrorMessage(err));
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
              {isEdit ? (
                <Pencil className="h-4.5 w-4.5" />
              ) : (
                <FolderOpen className="h-5 w-5" />
              )}
            </div>
            <div>
              <h2 className="text-[16px] font-semibold text-slate-900 dark:text-white">
                {isEdit ? t.modals.share.editTitle : t.modals.share.createTitle}
              </h2>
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
          {/* Path picker */}
          <div>
            <label className="mb-1.5 block text-xs font-medium text-slate-700 dark:text-slate-300">
              {t.modals.share.pathLabel}
            </label>
            <div className="flex gap-2">
              <input
                type="text"
                value={path}
                disabled={isEdit}
                onChange={(e) => {
                  const val = e.target.value;
                  setPath(val);
                  if (!name.trim() && val.trim()) {
                    setName(deriveNameFromPath(val.trim()));
                  }
                }}
                placeholder={isMac ? t.shares.pickFolder : t.modals.share.pathPlaceholder}
                className="min-w-0 flex-1 rounded-xl border border-slate-200 bg-white px-3 py-2 text-sm text-slate-900 placeholder:text-slate-400 focus:border-teal-500 focus:ring-2 focus:ring-teal-500/20 focus:outline-none disabled:bg-slate-100 disabled:text-slate-500 dark:border-white/10 dark:bg-[#13161C] dark:text-white dark:placeholder:text-slate-500 dark:disabled:bg-white/[0.04] dark:disabled:text-slate-400"
              />
              {!isEdit && (
                <button
                  type="button"
                  onClick={handleBrowse}
                  className="shrink-0 rounded-xl border border-slate-200 bg-slate-50 px-3 py-2 text-xs font-medium text-slate-700 transition-colors hover:bg-slate-100 dark:border-white/10 dark:bg-white/[0.05] dark:text-slate-200 dark:hover:bg-white/[0.1]"
                >
                  {t.modals.share.browse}
                </button>
              )}
            </div>
          </div>

          {/* Display name */}
          <div>
            <label className="mb-1.5 block text-xs font-medium text-slate-700 dark:text-slate-300">
              {t.modals.share.nameLabel}
            </label>
            <input
              type="text"
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder={t.modals.share.namePlaceholder}
              className="w-full rounded-xl border border-slate-200 bg-white px-3 py-2 text-sm text-slate-900 placeholder:text-slate-400 focus:border-teal-500 focus:ring-2 focus:ring-teal-500/20 focus:outline-none dark:border-white/10 dark:bg-[#13161C] dark:text-white dark:placeholder:text-slate-500 dark:focus:border-teal-400"
            />
          </div>

          {/* Password */}
          <div>
            <label className="mb-1.5 block text-xs font-medium text-slate-700 dark:text-slate-300">
              {t.modals.share.passwordLabel}
            </label>
            <div className="relative">
              <Lock className="pointer-events-none absolute top-1/2 left-3 h-4 w-4 -translate-y-1/2 text-slate-400" />
              <input
                type={showPassword ? "text" : "password"}
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                autoFocus={Boolean(path)}
                placeholder={
                  isEdit
                    ? t.modals.share.passwordEditPlaceholder
                    : t.modals.share.passwordCreatePlaceholder
                }
                className="w-full rounded-xl border border-slate-200 bg-white py-2 pr-10 pl-9 text-sm text-slate-900 placeholder:text-slate-400 focus:border-teal-500 focus:ring-2 focus:ring-teal-500/20 focus:outline-none dark:border-white/10 dark:bg-[#13161C] dark:text-white dark:placeholder:text-slate-500 dark:focus:border-teal-400"
              />
              <button
                type="button"
                onClick={() => setShowPassword((v) => !v)}
                tabIndex={-1}
                className="absolute top-1/2 right-2.5 -translate-y-1/2 rounded-md p-1 text-slate-400 transition-colors hover:text-slate-600 dark:hover:text-slate-200"
              >
                {showPassword ? (
                  <EyeOff className="h-4 w-4" />
                ) : (
                  <Eye className="h-4 w-4" />
                )}
              </button>
            </div>
            <p className="mt-1 text-[11px] text-slate-500 dark:text-slate-400">
              {isMac ? t.modals.share.macPasswordHint : t.modals.share.passwordHint}
            </p>
          </div>

          {/* Segmented RO/RW permission selector */}
          <div>
            <label className="mb-1.5 flex items-center gap-1.5 text-xs font-medium text-slate-700 dark:text-slate-300">
              <Shield className="h-3.5 w-3.5 text-slate-400" />
              {t.modals.share.permissionLabel}
            </label>
            <div className="grid grid-cols-2 gap-2 rounded-xl border border-slate-200/80 bg-[#F6F7F9] p-1 dark:border-white/[0.07] dark:bg-[#13161C]">
              <button
                type="button"
                onClick={() => setReadOnly(false)}
                className={`rounded-lg px-3 py-2 text-left transition-all ${
                  !readOnly
                    ? "bg-white text-teal-700 shadow-xs dark:bg-[#222631] dark:text-teal-300"
                    : "text-slate-600 hover:text-slate-900 dark:text-slate-400 dark:hover:text-slate-200"
                }`}
              >
                <div className="text-xs font-semibold">{t.common.readWrite}</div>
                <div className="mt-0.5 text-[10.5px] opacity-75">
                  {t.modals.share.readWriteDesc}
                </div>
              </button>
              <button
                type="button"
                onClick={() => setReadOnly(true)}
                className={`rounded-lg px-3 py-2 text-left transition-all ${
                  readOnly
                    ? "bg-white text-teal-700 shadow-xs dark:bg-[#222631] dark:text-teal-300"
                    : "text-slate-600 hover:text-slate-900 dark:text-slate-400 dark:hover:text-slate-200"
                }`}
              >
                <div className="text-xs font-semibold">{t.common.readOnly}</div>
                <div className="mt-0.5 text-[10.5px] opacity-75">
                  {t.modals.share.readOnlyDesc}
                </div>
              </button>
            </div>
          </div>

          {/* Error */}
          {errorMsg && (
            <div className="flex items-start gap-2 rounded-xl border border-rose-500/25 bg-rose-500/10 px-3 py-2.5 text-xs font-medium text-rose-700 dark:text-rose-300">
              <AlertCircle className="mt-0.5 h-4 w-4 shrink-0" />
              <span className="break-words">{errorMsg}</span>
            </div>
          )}

          {/* Footer */}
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
              {isEdit ? t.modals.share.saveBtn : t.modals.share.createBtn}
            </button>
          </div>
        </form>
      </div>
    </div>
  );
}
