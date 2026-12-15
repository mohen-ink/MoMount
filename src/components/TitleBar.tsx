import { useEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Minus, Square, X } from "lucide-react";
import { useI18n } from "../i18n";
import { isTauriRuntime } from "../services/api";

function RestoreIcon({ className }: { className?: string }) {
  return (
    <svg
      viewBox="0 0 12 12"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.25"
      className={className}
      aria-hidden="true"
    >
      <rect x="1.75" y="3.75" width="6.5" height="6.5" rx="1" />
      <path d="M3.75 3.75V2.75a1 1 0 0 1 1-1h4.5a1 1 0 0 1 1 1v4.5a1 1 0 0 1-1 1h-1" />
    </svg>
  );
}

export function TitleBar({ isMac }: { isMac: boolean }) {
  const { t } = useI18n();
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    if (isMac || !isTauriRuntime()) return;
    const win = getCurrentWindow();
    let active = true;
    let unlisten: (() => void) | null = null;

    const syncMaximized = () => {
      win
        .isMaximized()
        .then((val) => {
          if (active) setMaximized(val);
        })
        .catch(() => {});
    };

    syncMaximized();
    win
      .onResized(() => {
        syncMaximized();
      })
      .then((fn) => {
        if (active) {
          unlisten = fn;
        } else {
          fn();
        }
      })
      .catch(() => {});

    return () => {
      active = false;
      unlisten?.();
    };
  }, [isMac]);

  const handleMinimize = () => {
    if (!isTauriRuntime()) return;
    getCurrentWindow().minimize().catch(() => {});
  };

  const handleToggleMaximize = () => {
    if (!isTauriRuntime()) return;
    getCurrentWindow().toggleMaximize().catch(() => {});
  };

  const handleClose = () => {
    if (!isTauriRuntime()) return;
    getCurrentWindow().close().catch(() => {});
  };

  return (
    <header className="flex h-9 shrink-0 items-center justify-between select-none">
      {/* Immersive full-width drag region */}
      <div
        data-tauri-drag-region
        onDoubleClick={handleToggleMaximize}
        className="h-full flex-1"
      />

      {/* Native-ergonomic Windows 11 window controls */}
      {!isMac && <div className="flex h-full shrink-0 items-center">
        <button
          type="button"
          onClick={handleMinimize}
          title={t.window.minimize}
          aria-label={t.window.minimize}
          className="flex h-9 w-11 items-center justify-center text-slate-500 transition-colors hover:bg-slate-900/[0.06] hover:text-slate-900 dark:text-slate-400 dark:hover:bg-white/[0.08] dark:hover:text-white"
        >
          <Minus className="h-3.5 w-3.5" strokeWidth={1.8} />
        </button>

        <button
          type="button"
          onClick={handleToggleMaximize}
          title={maximized ? t.window.restore : t.window.maximize}
          aria-label={maximized ? t.window.restore : t.window.maximize}
          className="flex h-9 w-11 items-center justify-center text-slate-500 transition-colors hover:bg-slate-900/[0.06] hover:text-slate-900 dark:text-slate-400 dark:hover:bg-white/[0.08] dark:hover:text-white"
        >
          {maximized ? (
            <RestoreIcon className="h-3 w-3" />
          ) : (
            <Square className="h-3 w-3" strokeWidth={1.7} />
          )}
        </button>

        <button
          type="button"
          onClick={handleClose}
          title={t.window.close}
          aria-label={t.window.close}
          className="flex h-9 w-11 items-center justify-center text-slate-500 transition-colors hover:bg-[#E81123] hover:text-white dark:text-slate-400 dark:hover:bg-[#E81123] dark:hover:text-white"
        >
          <X className="h-3.5 w-3.5" strokeWidth={1.8} />
        </button>
      </div>}
    </header>
  );
}
