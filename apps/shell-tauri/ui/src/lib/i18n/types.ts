export type LangPref = "auto" | "zh-CN" | "zh-TW" | "en" | "ja" | "ko" | "vi" | "ru" | "es";
export type ResolvedLang = Exclude<LangPref, "auto">;

export interface LangOption {
  id: LangPref;
  /** Native display name (never translated). */
  nativeName: string;
  /** Secondary subtitle shown in settings. */
  subLabel: string;
  /** BCP-47 tag for <html lang> and Intl APIs. */
  bcp47: string;
}

export interface LocalePattern {
  re: RegExp;
  to: string;
}

export interface LocalePack {
  dict: Record<string, string>;
  patterns: LocalePattern[];
}

export const LANG_OPTIONS: LangOption[] = [
  { id: "auto", nativeName: "跟随系统 / Auto", subLabel: "System", bcp47: "" },
  { id: "zh-CN", nativeName: "简体中文", subLabel: "Chinese (Simplified)", bcp47: "zh-CN" },
  { id: "zh-TW", nativeName: "繁體中文", subLabel: "Chinese (Traditional)", bcp47: "zh-TW" },
  { id: "en", nativeName: "English", subLabel: "English", bcp47: "en" },
  { id: "ja", nativeName: "日本語", subLabel: "Japanese", bcp47: "ja" },
  { id: "ko", nativeName: "한국어", subLabel: "Korean", bcp47: "ko" },
  { id: "vi", nativeName: "Tiếng Việt", subLabel: "Vietnamese", bcp47: "vi" },
  { id: "ru", nativeName: "Русский", subLabel: "Russian", bcp47: "ru" },
  { id: "es", nativeName: "Español", subLabel: "Spanish", bcp47: "es" },
];

export const VALID_PREFS = new Set<LangPref>(LANG_OPTIONS.map((o) => o.id));
