import { useEffect, useState } from "react";
import {
  X,
  Eye,
  EyeOff,
  HardDrive,
  Lock,
  AlertCircle,
  Loader2,
  Server,
} from "lucide-react";
import { useI18n } from "../i18n";
import {
  api,
  isWinFspMissingError,
  localizeBackendError,
} from "../services/api";
import type {
  MountStatusView,
  PeerView,
  RemoteShareView,
} from "../types/ipc";

export type MountModalTarget =
  | {
      mode: "mount";
      peer: PeerView;
      share: RemoteShareView;
    }
  | {
      mode: "reconnect";
      mount: MountStatusView;
    };

interface MountModalProps {
  isMac: boolean;
  mountsRoot: string | null;
  target: MountModalTarget | null;
  onClose: () => void;
  onSuccess: (mounted: MountStatusView) => void;
  onRequireWinFsp: () => void;
}

export function MountModal({
  isMac,
  mountsRoot,
  target,
  onClose,
  onSuccess,
  onRequireWinFsp,
}: MountModalProps) {
  const { t, locale } = useI18n();
  const [password, setPassword] = useState("");
  const [showPassword, setShowPassword] = useState(false);
  const [driveLetters, setDriveLetters] = useState<string[]>([]);
  const [mountPath, setMountPath] = useState("");
  const [selectedDrive, setSelectedDrive] = useState("");
  const [rememberAndAuto, setRememberAndAuto] = useState(true);
  const [submitting, setSubmitting] = useState(false);
  const [loadingDrives, setLoadingDrives] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  useEffect(() => {
    if (!target) return;
    setPassword("");
    setShowPassword(false);
    setRememberAndAuto(true);
    setErrorMsg(null);
    setSubmitting(false);

    if (isMac) {
      if (target.mode === "mount") {
        const name = Array.from(target.share.name.trim().replace(/[\\/:*?"<>|\x00-\x1f]/g, "_"))
          .slice(0, 32).join("") || "MoMount";
        const suffix = crypto.getRandomValues(new Uint32Array(1))[0].toString(16).padStart(8, "0");
        setMountPath(mountsRoot ? `${mountsRoot}/${name}-${suffix}` : "");
      }
      return;
    }

    let active = true;
    if (target.mode === "mount") {
      setLoadingDrives(true);
      api
        .listFreeDriveLetters()
        .then((letters) => {
          if (!active) return;
          const normalized = letters.map((l) =>
            l.replace(":", "").toUpperCase()
          );
          setDriveLetters(normalized);
          setSelectedDrive(normalized[0] ?? "");
        })
        .catch(() => {
          if (!active) return;
          setDriveLetters(["Z", "Y", "X", "W", "V"]);
          setSelectedDrive("Z");
        })
        .finally(() => {
          if (active) setLoadingDrives(false);
        });
    } else {
      setSelectedDrive(target.mount.driveLetter.replace(":", "").toUpperCase());
    }

    return () => {
      active = false;
    };
  }, [target, isMac, mountsRoot]);

  useEffect(() => {
    if (!target) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !submitting) onClose();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [target, submitting, onClose]);

  if (!target) return null;

  const isReconnect = target.mode === "reconnect";
  const shareName = isReconnect ? target.mount.shareName : target.share.name;
  const deviceName = isReconnect
    ? target.mount.deviceName
    : target.peer.deviceName;
  const hostIp = isReconnect ? target.mount.ip : target.peer.ip;
  const readOnly = isReconnect ? target.mount.readOnly : target.share.readOnly;

  const formatMountError = (err: unknown): string => {
    return localizeBackendError(err, locale);
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);

    if (!password.trim()) {
      setErrorMsg(t.modals.mount.errorPasswordRequired);
      return;
    }
    if (!isReconnect && !isMac && !selectedDrive) {
      setErrorMsg(t.modals.mount.errorDriveRequired);
      return;
    }

    setSubmitting(true);
    try {
      if (isReconnect) {
        const res = await api.reconnectMount(target.mount.mountId, password);
        onSuccess(res);
      } else {
        const res = await api.mountRemoteShare({
          deviceId: target.peer.deviceId,
          deviceName: target.peer.deviceName,
          shareId: target.share.shareId,
          shareName: target.share.name,
          ip: target.peer.ip,
          controlPort: target.peer.controlPort,
          driveLetter: isMac ? "" : selectedDrive,
          mountPath: isMac ? mountPath : undefined,
          password,
          rememberPassword: rememberAndAuto,
          autoMount: rememberAndAuto,
          isManual: target.peer.isManual,
          readOnly: target.share.readOnly,
        });
        onSuccess(res);
      }
    } catch (err) {
      if (!isMac && isWinFspMissingError(err)) {
        onClose();
        onRequireWinFsp();
        return;
      }
      setErrorMsg(formatMountError(err));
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
              <HardDrive className="h-5 w-5" />
            </div>
            <div>
              <h2 className="text-[16px] font-semibold text-slate-900 dark:text-white">
                {isReconnect
                  ? t.modals.mount.reconnectTitle
                  : t.modals.mount.title}
              </h2>
              <p className="mt-0.5 text-xs text-slate-500 dark:text-slate-400">
                {deviceName} · <span className="tabular-nums">{hostIp}</span>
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

        {/* Target share summary */}
        <div className="mt-4 flex items-center justify-between rounded-xl border border-slate-200/80 bg-[#F6F7F9] px-3.5 py-2.5 dark:border-white/[0.07] dark:bg-[#13161C]">
          <div className="flex min-w-0 items-center gap-2.5">
            <Server className="h-4 w-4 shrink-0 text-slate-400" />
            <div className="min-w-0">
              <div className="truncate text-[13px] font-semibold text-slate-800 dark:text-slate-100">
                {shareName}
              </div>
              <div className="text-[11px] text-slate-500 dark:text-slate-400">
                {t.modals.mount.hostDevice}: {deviceName}
              </div>
            </div>
          </div>
          <span
            className={`shrink-0 rounded-md px-2 py-0.5 text-[11px] font-medium ${
              readOnly
                ? "bg-slate-200/80 text-slate-600 dark:bg-white/10 dark:text-slate-300"
                : "bg-teal-500/12 text-teal-700 dark:bg-teal-400/15 dark:text-teal-300"
            }`}
          >
            {readOnly ? t.common.readOnly : t.common.readWrite}
          </span>
        </div>

        <form onSubmit={handleSubmit} className="mt-4 space-y-4">
          {/* Password field */}
          <div>
            <label className="mb-1.5 block text-xs font-medium text-slate-700 dark:text-slate-300">
              {t.modals.mount.passwordLabel}
            </label>
            <div className="relative">
              <Lock className="pointer-events-none absolute top-1/2 left-3 h-4 w-4 -translate-y-1/2 text-slate-400" />
              <input
                type={showPassword ? "text" : "password"}
                value={password}
                onChange={(e) => {
                  setPassword(e.target.value);
                  if (errorMsg) setErrorMsg(null);
                }}
                autoFocus
                placeholder={t.modals.mount.passwordPlaceholder}
                className="w-full rounded-xl border border-slate-200 bg-white py-2.5 pr-10 pl-9 text-sm text-slate-900 placeholder:text-slate-400 focus:border-teal-500 focus:ring-2 focus:ring-teal-500/20 focus:outline-none dark:border-white/10 dark:bg-[#13161C] dark:text-white dark:placeholder:text-slate-500 dark:focus:border-teal-400"
              />
              <button
                type="button"
                onClick={() => setShowPassword((v) => !v)}
                className="absolute top-1/2 right-2.5 -translate-y-1/2 rounded-md p-1 text-slate-400 transition-colors hover:text-slate-600 dark:hover:text-slate-200"
                tabIndex={-1}
              >
                {showPassword ? (
                  <EyeOff className="h-4 w-4" />
                ) : (
                  <Eye className="h-4 w-4" />
                )}
              </button>
            </div>
          </div>

          {!isReconnect && isMac && (
            <div>
              <div className="mb-1.5 text-xs font-medium">{t.modals.mount.mountFolder}</div>
              <div className="flex items-center gap-2 rounded-xl border border-slate-200 px-3 py-2 text-xs dark:border-white/10">
                <span className="flex-1 break-all" title={mountPath}>{mountPath}</span>
                <button
                  type="button"
                  disabled={submitting}
                  className="shrink-0 font-semibold text-teal-700 dark:text-teal-400"
                  onClick={async () => {
                    try {
                      const folder = await api.pickDirectory();
                      if (folder) {
                        setMountPath(folder);
                        setErrorMsg(null);
                      }
                    } catch (err) {
                      setErrorMsg(formatMountError(err));
                    }
                  }}
                >
                  {t.modals.mount.chooseFolder}
                </button>
              </div>
            </div>
          )}

          {!isReconnect && !isMac && (
            <div>
              <div className="mb-1.5 flex items-center justify-between">
                <label className="text-xs font-medium text-slate-700 dark:text-slate-300">
                  {t.modals.mount.driveLetterLabel}
                </label>
                {selectedDrive && (
                  <span className="tabular-nums text-xs font-semibold text-teal-600 dark:text-teal-400">
                    {selectedDrive}:
                  </span>
                )}
              </div>

              {loadingDrives ? (
                <div className="flex h-10 items-center gap-2 rounded-xl border border-slate-200/80 bg-[#F6F7F9] px-3 text-xs text-slate-500 dark:border-white/[0.07] dark:bg-[#13161C]">
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  {t.common.loading}
                </div>
              ) : driveLetters.length === 0 ? (
                <div className="rounded-xl border border-rose-500/20 bg-rose-500/10 px-3 py-2 text-xs text-rose-600 dark:text-rose-300">
                  {t.modals.mount.noFreeDrives}
                </div>
              ) : (
                <div className="grid max-h-28 grid-cols-7 gap-1.5 overflow-y-auto rounded-xl border border-slate-200/80 bg-[#F6F7F9] p-2 dark:border-white/[0.07] dark:bg-[#13161C]">
                  {driveLetters.map((letter) => {
                    const active = selectedDrive === letter;
                    return (
                      <button
                        key={letter}
                        type="button"
                        onClick={() => setSelectedDrive(letter)}
                        className={`tabular-nums rounded-lg py-1.5 text-xs font-semibold transition-all ${
                          active
                            ? "bg-teal-600 text-white shadow-xs dark:bg-teal-500 dark:text-slate-950"
                            : "bg-white text-slate-700 hover:bg-teal-500/10 hover:text-teal-700 dark:bg-[#1E222B] dark:text-slate-300 dark:hover:bg-teal-400/15 dark:hover:text-teal-300"
                        }`}
                      >
                        {letter}:
                      </button>
                    );
                  })}
                </div>
              )}
            </div>
          )}

          {/* Remember password & auto-reconnect toggle */}
          {!isReconnect && (
            <label className="flex cursor-pointer items-start gap-2.5 rounded-xl border border-slate-200/80 bg-[#F6F7F9]/80 p-3 transition-colors hover:bg-slate-100/80 dark:border-white/[0.07] dark:bg-[#13161C] dark:hover:bg-white/[0.03]">
              <input
                type="checkbox"
                checked={rememberAndAuto}
                onChange={(e) => setRememberAndAuto(e.target.checked)}
                className="mt-0.5 h-4 w-4 rounded border-slate-300 text-teal-600 accent-teal-600 focus:ring-teal-500/30"
              />
              <div className="min-w-0 flex-1">
                <div className="text-xs font-medium text-slate-800 dark:text-slate-200">
                  {t.modals.mount.rememberLabel}
                </div>
                <div className="mt-0.5 text-[11px] leading-relaxed text-slate-500 dark:text-slate-400">
                  {isMac ? t.modals.mount.macRemember : t.modals.mount.rememberHint}
                </div>
              </div>
            </label>
          )}

          {/* Inline error */}
          {errorMsg && (
            <div className="flex items-start gap-2 rounded-xl border border-rose-500/25 bg-rose-500/10 px-3 py-2.5 text-xs font-medium text-rose-700 dark:text-rose-300">
              <AlertCircle className="mt-0.5 h-4 w-4 shrink-0" />
              <span>{errorMsg}</span>
            </div>
          )}

          {/* Actions */}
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
              disabled={submitting || (!isReconnect && !isMac && !selectedDrive)}
              className="inline-flex items-center gap-1.5 rounded-xl bg-teal-600 px-4 py-2 text-xs font-semibold text-white shadow-xs transition-colors hover:bg-teal-700 disabled:opacity-60 dark:bg-teal-500 dark:text-slate-950 dark:hover:bg-teal-400"
            >
              {submitting && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
              {submitting
                ? t.modals.mount.mounting
                : isReconnect
                  ? t.modals.mount.submitReconnect
                  : t.modals.mount.submitMount}
            </button>
          </div>
        </form>
      </div>
    </div>
  );
}
