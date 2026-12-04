import React, { createContext, useContext, useMemo } from "react";
import { zhCN, type TranslationDict } from "./zh-CN";
import { enUS } from "./en-US";

export type SupportedLocale = "zh-CN" | "en-US";

interface I18nContextValue {
  locale: SupportedLocale;
  t: TranslationDict;
  fmt: (template: string, vars: Record<string, string | number>) => string;
}

const I18nContext = createContext<I18nContextValue>({
  locale: "zh-CN",
  t: zhCN,
  fmt: formatTemplate,
});

export function formatTemplate(
  template: string,
  vars: Record<string, string | number>
): string {
  return template.replace(/\{(\w+)\}/g, (_, key: string) =>
    vars[key] !== undefined ? String(vars[key]) : `{${key}}`
  );
}

export function normalizeLocale(lang?: string | null): SupportedLocale {
  if (!lang) return "zh-CN";
  const lower = lang.toLowerCase();
  if (lower.startsWith("en")) return "en-US";
  return "zh-CN";
}

export function I18nProvider({
  language,
  children,
}: {
  language: string;
  children: React.ReactNode;
}) {
  const locale = normalizeLocale(language);
  const value = useMemo<I18nContextValue>(
    () => ({
      locale,
      t: locale === "en-US" ? enUS : zhCN,
      fmt: formatTemplate,
    }),
    [locale]
  );

  return <I18nContext.Provider value={value}>{children}</I18nContext.Provider>;
}

export function useI18n() {
  return useContext(I18nContext);
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let val = bytes;
  let idx = 0;
  while (val >= 1024 && idx < units.length - 1) {
    val /= 1024;
    idx += 1;
  }
  return `${val >= 100 || idx === 0 ? val.toFixed(0) : val.toFixed(1)} ${units[idx]}`;
}

export function formatSpeed(bytesPerSec: number): string {
  if (!Number.isFinite(bytesPerSec) || bytesPerSec < 1024) return "";
  return `${formatBytes(bytesPerSec)}/s`;
}
